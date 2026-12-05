## One HTML file, shared data for the whole group

Sometimes a project needs a tool no off-the-shelf workspace has: a tournament bracket, a daily habit scoreboard, a split-expense tally or a small simulator. With a **Custom app** space, you write a single HTML file (up to **512 KB**) with your own CSS, JavaScript and libraries from CDNs.

SandHouse gives your app a small `sandhouse` JavaScript object, so it knows who's using it and keeps data shared by everyone on the board:

- **Shared key-value storage:** read, write, list and delete board-wide data with `sandhouse.get`, `sandhouse.set`, `sandhouse.list` and `sandhouse.delete`.
- **Live updates:** subscribe with `sandhouse.onChange`, so when one person logs a score or casts a vote, everyone else's screen updates right away.
- **Who and where:** read the current member and the board with `sandhouse.me` and `sandhouse.board`.

Each app can keep up to 2,000 keys or 4 MB, with values up to 64 KB each. Saving needs the **Edit content** permission, so viewers can use an app without changing its data.

## Sealed off, and quick to write with AI

Custom apps run in a sealed-off frame, apart from the rest of SandHouse and your account. Only roles allowed to manage spaces can change the app's code, while every board member can open and use it.

**Tip:** if you [connect an AI assistant over MCP](/features/mcp-server), you don't have to write the HTML by hand. Just ask: "Make our board's app a reading tracker where everyone logs the chapters they've finished."

The full API and its limits are in [Custom apps](/docs/custom-apps) in the help centre.
