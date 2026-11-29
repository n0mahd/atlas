# MCP gateway and keystore

Agents reach MCP servers that need a key through the hub: they send their machine's
gateway token, the hub adds the key from its keystore and forwards (remote servers) or
bridges to a stdio command it runs itself (hub servers). Servers come only from the latest
signed update's `mcp.toml`.

## Routes
- /gateway/{server}, routed for any method: POST for messages, GET and DELETE passed through for remote servers (the map test reads only get/post routes)
- `POST /api/gateway/token`
- `POST /machines/{id}/gateway/revoke`
- `GET /mcp/bring-in/key`
- `POST /mcp/bring-in/key`
- `POST /mcp/keys`
- `POST /mcp/keys/{name}/remove`

## Sub-features
- **Tokens**: atlasd asks `POST /api/gateway/token` with its client token and gets an
  `atg_…` token (rotated on each call, stored as a hash). A revoked client gets 403 until
  it is paired again. Unpairing or removing the machine drops its token.
- **Methods**: POST is checked in full and forwarded as read; GET and DELETE pass only without a body; anything else gets 405. With a `tools` list only the handshake, discovery, ping, notifications and allowed tools pass (others get -32601).
- **Scope and allowlist**: `machines` limits who may use a server (403), `tools` filters
  `tools/list` and refuses `tools/call` with JSON-RPC -32602; `Mcp-Method`/`Mcp-Name`
  headers must agree with the body.
- **Keys**: `Authorization: Bearer <key>` or a named header; never in a response, the log,
  a page or a file other than the keystore's age files. Redirects are not followed.
- **Hub servers**: started only from the signed update, restarted with backoff, stopped
  when the update drops them; a missing key keeps one waiting.
- **Use log**: Settings → MCP gateway use, the newest 50 of the last 500 uses (machine,
  server, tool, verdict).
- **Revoke**: Machines, per client, "Revoke gateway", behind a fresh passkey tap.
- **Keys on the MCP page**: Keys section, Add a key (name + write-only field) and per key Set/Replace and Remove, each behind a fresh passkey tap (`set_key`, `drop_key:<name>`). The answer is a redirect; the page never holds a key, not even as a value attribute.
- **Bring in with its key**: Outside Atlas, a server whose Pi, Antigravity or Codex config holds one key gets "Bring in with its key"; the confirmation page names each step (store the key, add to mcp.toml, remove the entry from the agent's file, keep a copy without the key) and a fresh tap (`bring_in_key`) does them. The agent's file must hold the bytes the page was made from, checked before anything moves and again before it is rewritten. Claude Code's `~/.claude.json` is never edited.
- **CLI**: `atlas-hub keystore list|set|remove|export|restore`.

## How to get to it (owner's view)
Machines → a paired client's "Gateway:" line; Settings → MCP gateway use.

## Journeys
`e2e/journeys/distribute/gateway.spec.mjs`: a key set with the CLI, a remote server sent in an update, an agent calling it with its gateway token, the use log in Settings and revoking with a tap, at 1280, 390 and 320 wide.
Rust: `crates/atlas-gateway/tests/` (remote.rs, hub_run.rs, sdk.rs against rmcp at both
protocol versions), `crates/atlas-web/src/gateway.rs` tests (signed-only servers,
revocation, the log page), `crates/atlas-hub/tests/keystore_cli.rs`.

## Evidence
Screenshots of Machines with a gateway line and the revoke tap, and of Settings' use log.

## Gaps
- The MCP page doesn't yet list gateway servers or set keys (phase 2 of the slice).
- atlasd doesn't yet fetch the token or write it into agent configs.

## Gotchas
- The gateway serves nothing until an update is signed after `mcp.toml` gains a hub or
  remote entry.
