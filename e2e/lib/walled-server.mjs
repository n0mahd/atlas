// A hub-run MCP server for the sandbox journeys: newline-delimited JSON-RPC on stdin and
// stdout, no dependencies. Arguments: a root folder, then paths relative to it. Its one
// tool, `probe`, tries to read each and says what it got (false, true for a file, the
// names in a folder), and whether its key arrived (as a SHA-256, never the key itself).
// Relative paths keep the hub's own rules from reading them as paths to run.

import crypto from "node:crypto";
import fs from "node:fs";
import readline from "node:readline";

const [root, ...rel] = process.argv.slice(2);
const targets = rel.map((r) => `${root}/${r}`);

function probe() {
  const read = {};
  // Keyed by the relative path, as the journey names them.
  for (const t of targets) {
    try {
      read[t.slice(root.length + 1)] = fs.statSync(t).isDirectory() ? fs.readdirSync(t).sort() : fs.readFileSync(t) && true;
    } catch {
      read[t.slice(root.length + 1)] = false;
    }
  }
  const key = process.env.PROBE_KEY ?? "";
  return {
    key_sha256: key ? crypto.createHash("sha256").update(key).digest("hex") : "",
    read,
    home: process.env.HOME,
    cwd: process.cwd(),
    env: Object.keys(process.env).sort(),
    path_all_visible: (process.env.PATH ?? "").split(":").every((d) => {
      try {
        return fs.statSync(d).isDirectory();
      } catch {
        return false;
      }
    }),
  };
}

const answer = (id, result) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n");

readline.createInterface({ input: process.stdin }).on("line", (line) => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  if (msg.id === undefined) return;
  if (msg.method === "initialize")
    answer(msg.id, { protocolVersion: "2025-11-25", capabilities: { tools: {} }, serverInfo: { name: "walled", version: "1" } });
  else if (msg.method === "tools/list")
    answer(msg.id, { tools: [{ name: "probe", inputSchema: { type: "object" } }] });
  else if (msg.method === "tools/call")
    answer(msg.id, { content: [{ type: "text", text: JSON.stringify(probe()) }] });
  else process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "no" } }) + "\n");
});
