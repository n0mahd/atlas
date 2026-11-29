// The MCP gateway as the owner and an agent meet it: a key set on the hub with
// `atlas-hub keystore set`, a remote server in a signed update, an agent calling it with
// its machine's gateway token, the use log in Settings, and revoking the token from
// Machines with a passkey tap. Screens at 1280, 390 and 320 wide, light.

import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { spawn } from "node:child_process";

import { test, expect, shot } from "../../lib/owner.mjs";
import { BIN, machine, publishDebugBuild, sandboxEnv } from "../../lib/world.mjs";
import { atlasd, commitFiles, hubCommand, sendNow } from "../../lib/distribute.mjs";
import { pairCodeFrom } from "../../lib/screens.mjs";

test.use({ worldOptions: { tag: "gateway" } });

const KEY = "test-key-not-real-0001";
const WIDTHS = [1280, 390, 320];

/** A stand-in MCP server that records the Authorization it was sent. */
function upstream() {
  const seen = [];
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      seen.push(req.headers.authorization ?? "");
      const msg = JSON.parse(body);
      const result =
        msg.method === "tools/list"
          ? { tools: [{ name: "search", inputSchema: { type: "object" } }, { name: "delete", inputSchema: { type: "object" } }] }
          : { content: [{ type: "text", text: `called ${msg.params?.name}` }] };
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify({ jsonrpc: "2.0", id: msg.id, result }));
    });
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve({ server, seen, port: server.address().port })));
}

/** `atlas-hub keystore <args>` with `input` on standard input, as the owner types it. */
function keystore(world, input, ...args) {
  return new Promise((resolve, reject) => {
    const child = spawn(path.join(BIN, "atlas-hub"), ["keystore", ...args], {
      env: sandboxEnv(world.home, { ...world.env, ATLAS_HUB_CONFIG: world.config }),
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (out += d));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, out }));
    child.stdin.end(input);
  });
}

async function shots(owner, label) {
  for (const width of WIDTHS) {
    await owner.setViewportSize({ width, height: 900 });
    await shot(owner, `${label} ${width}`);
  }
  await owner.setViewportSize({ width: 1280, height: 900 });
}

const rpc = (id, method, params) => JSON.stringify({ jsonrpc: "2.0", id, method, ...(params ? { params } : {}) });

test("An agent reaches a keyed server through the gateway; the owner sees it and revokes the token", async ({ owner, world }, info) => {
  test.skip(info.project.name !== "desktop", "one run covers every width");
  await owner.emulateMedia({ colorScheme: "light" });
  const up = await upstream();

  // The owner stores the key on the hub. It is never echoed.
  const set = await keystore(world, `${KEY}\n`, "set", "search");
  expect(set.code, set.out).toBe(0);
  expect(set.out).toContain("Stored search");
  expect(set.out).not.toContain(KEY);

  // A remote server in mcp.toml, sent in a signed update.
  commitFiles(world, world.knowledge, {
    "mcp.toml": `version = 1\n[servers.search]\nkind = "remote"\nurl = "http://127.0.0.1:${up.port}/mcp"\nkey = "search"\ntools = ["search"]\n`,
  }, "A keyed search server");
  await sendNow(owner);

  // A paired machine's atlasd gets its gateway token with its own client token.
  // Paired with a code from `atlas-hub pair-code`, as the owner can on the hub.
  publishDebugBuild(world);
  const issuedCode = await hubCommand(world, "pair-code");
  expect(issuedCode.code, issuedCode.out).toBe(0);
  const laptop = machine(world, "laptop");
  const paired = await atlasd(laptop, ["pair", world.url, pairCodeFrom(issuedCode.out), "--machine", "laptop"]);
  expect(paired.code, paired.out).toBe(0);
  const client = fs.readFileSync(path.join(laptop.home, ".config/atlas/client.toml"), "utf8");
  const clientToken = client.match(/token = "([0-9a-f]{64})"/)[1];
  const issued = await fetch(`${world.url}/api/gateway/token`, { method: "POST", headers: { authorization: `Bearer ${clientToken}` } });
  expect(issued.status).toBe(200);
  const { token, url } = await issued.json();
  expect(url).toBe(`${world.url}/gateway/`);

  // The agent: the list is filtered, an allowed call goes through with the key added on
  // the hub, a refused one never reaches the server.
  const agent = (body) =>
    fetch(`${url}search`, { method: "POST", headers: { authorization: `Bearer ${token}`, "content-type": "application/json", accept: "application/json, text/event-stream" }, body });
  const list = await (await agent(rpc(1, "tools/list"))).text();
  expect(list).toContain("search");
  expect(list).not.toContain("delete");
  expect(await (await agent(rpc(2, "tools/call", { name: "search", arguments: { q: "atlas" } }))).text()).toContain("called search");
  const refused = await (await agent(rpc(3, "tools/call", { name: "delete", arguments: {} }))).text();
  expect(refused).toContain("doesn't allow");
  expect(up.seen.length).toBe(2);
  expect(up.seen.every((a) => a === `Bearer ${KEY}`)).toBe(true);

  // Settings → MCP gateway use.
  await owner.goto("/settings#gateway-log");
  const log = owner.locator("#gateway-log");
  await expect(log.getByRole("heading", { name: "Gateway use" })).toBeVisible();
  await expect(log.locator("tbody tr")).toHaveCount(2);
  await expect(log.locator("tbody tr").first()).toContainText("delete");
  await expect(log.locator("tbody tr").first()).toContainText("Refused");
  await log.scrollIntoViewIfNeeded();
  await shots(owner, "gateway use log");
  expect(await owner.content()).not.toContain(KEY);

  // Machines: the client's gateway line, and Revoke behind a passkey tap.
  await owner.goto("/machines");
  const row = owner.locator(".gateway-row", { hasText: "Gateway token · " });
  await expect(row).toBeVisible();
  await row.scrollIntoViewIfNeeded();
  await shots(owner, "machines gateway token");
  await row.locator("summary", { hasText: "Revoke" }).click();
  await row.locator("form button", { hasText: "Revoke" }).click();
  await owner.waitForURL(/flash=revoked/);
  await expect(owner.getByText("Gateway token revoked.", { exact: true })).toBeVisible();
  await expect(owner.locator(".gateway-row", { hasText: "Gateway token revoked" })).toBeVisible();
  await shots(owner, "gateway token revoked");

  expect((await agent(rpc(4, "tools/list"))).status).toBe(401);
  const again = await fetch(`${world.url}/api/gateway/token`, { method: "POST", headers: { authorization: `Bearer ${clientToken}` } });
  expect(again.status).toBe(403);
  expect(await owner.content()).not.toContain(token.slice(4));

  // The key is in no file but the keystore's encrypted ones.
  const hits = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile() && fs.readFileSync(p).includes(KEY)) hits.push(p);
    }
  };
  walk(world.root);
  expect(hits).toEqual([]);
  up.server.close();
});
