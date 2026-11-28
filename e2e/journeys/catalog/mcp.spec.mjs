// MCP: phase IV. The page only says servers are coming, reads no MCP config, and is out of
// the nav until it does something (c86668e).

import { test, expect, shot } from "../../lib/owner.mjs";

test("the MCP page says servers are coming, and the nav leaves it out", async ({ owner }) => {
  await owner.goto("/");
  await expect(owner.locator("nav a[href='/mcp']")).toHaveCount(0);
  await owner.goto("/mcp");
  await expect(owner.locator("header.masthead h1")).toHaveText("MCP servers");
  await expect(owner.locator("main .empty")).toHaveText("MCP servers are coming.");
  await expect(owner.locator("main .row")).toHaveCount(0);
  await expect(owner.locator(".edit-button")).toHaveCount(0);
  await shot(owner, "mcp");
});
