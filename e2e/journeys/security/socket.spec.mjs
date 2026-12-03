// The socket is the trust boundary. The hub refuses to serve when the folder holding it
// is open to other users (check_private in crates/mixtape-hub/src/main.rs), and believes
// the Tailscale login only on connections whose user id, as the kernel reports it, is
// tailscaled's (`serve_uid`, root by default): a process running as the hub's own user
// can reach the socket but can't claim the owner's login.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { test, expect } from "../../lib/owner.mjs";
import { BIN, OWNER, rawRequest, sandboxEnv, startHub, stopHub } from "../../lib/world.mjs";
import { request } from "../../lib/security.mjs";

test.use({ worldOptions: { label: "socket" }, enrol: false });

test("an open socket folder stops the hub from starting", async ({ world }) => {
  await stopHub(world);
  const config = fs.readFileSync(world.config, "utf8");
  try {
    for (const mode of [0o755, 0o770, 0o701, 0o707]) {
      const dir = fs.mkdtempSync(path.join(world.runtime, "o-"));
      fs.chmodSync(dir, mode);
      const alt = path.join(world.root, `hub-${mode.toString(8)}.toml`);
      fs.writeFileSync(alt, config.replace(/^socket = .*$/m, `socket = "${dir}/hub.sock"`));
      const r = spawnSync(path.join(BIN, "mixtape-hub"), [], {
        env: sandboxEnv(world.home, { MIXTAPE_HUB_CONFIG: alt }),
        encoding: "utf8",
        timeout: 15000,
      });
      expect(r.status, `mode ${mode.toString(8)}: ${r.stderr}`).toBe(1);
      expect(r.stderr).toContain("must belong to this user and be closed to others (chmod 700)");
    }
  } finally {
    // Delete the stale socket first, or startHub returns before the new hub listens.
    fs.rmSync(world.socket, { force: true });
    await startHub(world);
  }
  // The real one, in a 0700 folder, serves again.
  expect((await request(world, { path: "/" })).status).toBe(200);
});

test("a local process can't claim the owner's login on the socket", async ({ world }) => {
  const forged = { "tailscale-user-login": OWNER };
  const attempts = [
    { path: "/" },
    { path: "/settings" },
    { path: "/install" },
    { path: "/api/release" },
    { method: "POST", path: "/auth/signin/start", headers: { "content-type": "application/json" }, body: "{}" },
  ];
  // Control: this world's hub names this user as tailscaled (the proxy runs as it), so
  // the same bytes get in. What refuses them below is the user id, nothing else.
  expect((await rawRequest(world, { path: "/", headers: forged })).status).toBe(200);

  // The hub as installed: serve_uid left out, so only root's connections count.
  await stopHub(world);
  const config = fs.readFileSync(world.config, "utf8");
  try {
    fs.writeFileSync(world.config, config.replace(/^serve_uid = .*\n/m, ""));
    await startHub(world);
    for (const a of attempts) {
      const res = await rawRequest(world, { ...a, headers: { ...a.headers, ...forged } });
      expect(res.status, `${a.method ?? "GET"} ${a.path}`).toBe(403);
      expect(res.body).toContain("Mixtape answers only requests that come through tailscale serve.");
    }
    // The proxy is a process of this user too, so it is refused the same way.
    const viaProxy = await fetch(`${world.url}/`);
    expect(viaProxy.status).toBe(403);
    const log = fs.readFileSync(world.hubLog, "utf8");
    expect(log).toContain(`refused a request from user id ${process.getuid()}: only tailscaled (user id 0)`);
  } finally {
    await stopHub(world);
    fs.writeFileSync(world.config, config);
    await startHub(world);
  }
  expect((await rawRequest(world, { path: "/", headers: forged })).status).toBe(200);
});
