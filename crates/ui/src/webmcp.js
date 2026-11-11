// Offers SandHouse's MCP tools to an agent in the browser (WebMCP).
// The tools are the MCP server's own (tools/list); each call goes to
// /api/webmcp with the session cookie, where the board's MCP switch and
// the role's MCP permissions are checked, as for any MCP client.
//
// `document.modelContext` is the spec's; `navigator.modelContext` was
// Chrome's early preview, which unregistered tools by name.
const context = document.modelContext ?? navigator.modelContext;
if (context && window.isSecureContext && !window.__sandhouseWebMcp) {
  const controller = new AbortController();
  window.__sandhouseWebMcp = controller;
  const names = [];
  controller.signal.addEventListener("abort", () => {
    for (const name of names) {
      try {
        context.unregisterTool?.(name);
      } catch {}
    }
  });

  const rpc = async (method, params) => {
    const response = await fetch("/api/webmcp", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    });
    if (!response.ok) {
      throw new Error((await response.text()) || `SandHouse answered ${response.status}`);
    }
    const reply = await response.json();
    if (reply.error) throw new Error(reply.error.message);
    return reply.result;
  };

  try {
    const { tools } = await rpc("tools/list", {});
    for (const tool of tools) {
      if (controller.signal.aborted) break;
      try {
        await context.registerTool(
          {
            name: tool.name,
            title: tool.title,
            description: tool.description,
            inputSchema: tool.inputSchema,
            annotations: {
              readOnlyHint: Boolean(tool.annotations?.readOnlyHint),
              consequentialHint: Boolean(tool.annotations?.destructiveHint),
              // Boards hold what other people wrote.
              untrustedContentHint: true,
            },
            // The MCP result: `content`, `isError`, `structuredContent`.
            execute: (input) => rpc("tools/call", { name: tool.name, arguments: input ?? {} }),
          },
          { signal: controller.signal },
        );
        names.push(tool.name);
      } catch (err) {
        console.warn(`SandHouse: WebMCP tool ${tool.name} not registered:`, err);
      }
    }
  } catch (err) {
    console.warn("SandHouse: WebMCP tools not registered:", err);
  }
}
