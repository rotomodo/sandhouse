An AI assistant connected to SandHouse can read your boards and, if you let it, write in them for you. Ask it to turn your notes into a page, make a flash card deck for your study group, break a goal into work items, explain a diagram, or draw one.

Assistants connect over **MCP** (the Model Context Protocol), an open standard that Claude, ChatGPT, Codex, Cursor, OpenCode and many other tools support. The setup files, the plugin and the skills for each assistant are in our public repository, **[Retomodo/sandhouse-mcp-server](https://github.com/Retomodo/sandhouse-mcp-server)** on GitHub.

## Before you start

Two things have to be true for an assistant to reach a board:

1. **MCP is on for the board.** It's off until someone who manages the board turns it on: open the board's **Settings**, go to the **MCP** tab, and tick **Let members use MCP in this board**.
2. **Your role there includes MCP.** By default, collaborators, editors, admins and owners can read and write through MCP, and viewers can't use it. A board can change that; see [[What assistants can do]].

## The server address

Every assistant uses the same address:

```
https://sandhouse.app/mcp
```

The first time your assistant uses it, it opens SandHouse in your browser and asks you to sign in. You then choose:

- **What it can do:** read only, or read and write.
- **Boards:** all your boards (including ones you join later), or only the ones you tick.

Click **Allow**, and you're sent back to your assistant.

## Claude

**Claude Code.** Install the SandHouse plugin. It brings the server and skills that teach Claude to write pages, wikis, decks, work items and diagrams that fit SandHouse.

```sh
claude plugin marketplace add Retomodo/sandhouse-mcp-server
claude plugin install sandhouse@sandhouse
```

Then run `/mcp`, pick **sandhouse**, and sign in. The skills run as `/sandhouse:draft-page`, `/sandhouse:study-deck`, `/sandhouse:write-wiki` and `/sandhouse:plan-work`. Claude uses the general SandHouse and diagram skills on its own whenever you mention your boards.

**Claude on the web, desktop or phone.** Go to **Settings → Connectors → Add custom connector**, enter the server address above, and connect. Then turn SandHouse on in a chat from the tools menu.

## ChatGPT and Codex

**ChatGPT.** On chatgpt.com, open **Plugins**, click **+**, then **Add custom MCP server**. Enter the server address, choose OAuth, and install it. In a chat, mention it with **@**. Whether you can add your own servers depends on your ChatGPT plan and workspace settings.

**Codex** (the CLI, the IDE extension and the app). Add the plugin's marketplace, then install **sandhouse** from `/plugins`:

```sh
codex plugin marketplace add Retomodo/sandhouse-mcp-server
```

To add just the server instead, copy [`configs/codex/config.toml`](https://github.com/Retomodo/sandhouse-mcp-server/blob/main/configs/codex/config.toml) into `~/.codex/config.toml` and run `codex mcp login sandhouse`.

## Cursor

Use the **Add to Cursor** button in the [repository's README](https://github.com/Retomodo/sandhouse-mcp-server#cursor), or put this in `~/.cursor/mcp.json` (all projects) or `.cursor/mcp.json` (one project):

```json
{ "mcpServers": { "sandhouse": { "url": "https://sandhouse.app/mcp" } } }
```

Then click **Connect** next to SandHouse in Cursor's **Settings → MCP** to sign in.

## OpenCode

Add the `mcp` block from [`configs/opencode/opencode.json`](https://github.com/Retomodo/sandhouse-mcp-server/blob/main/configs/opencode/opencode.json) to `~/.config/opencode/opencode.json`. OpenCode asks you to sign in the first time it uses SandHouse, or run `opencode mcp auth sandhouse`.

## Skills for other assistants

The repository's skills teach an assistant how SandHouse works: where things go, how pages render, how to read and review a diagram, and to ask before making lots of changes. Claude Code and Codex get them with the plugin. For Cursor, OpenCode and other tools, clone the repository and run:

```sh
./scripts/install-skills.sh
```

## Tools that can't sign in

Scripts and tools without a browser sign-in can use a personal access token instead. Go to **Account → Access tokens**, fill in **New token** (a name, **What it can do**, **Boards**, and when it **Expires**), and click **Make token**. Copy it straight away, because it's shown only once. Send it with every request as a header:

```
Authorization: Bearer <your token>
```

Treat a token like a password. Keep it out of files you share or commit.

## Things to try

- "List my SandHouse boards and what's in them."
- "Turn these meeting notes into a page in the Notes space of my Product board."
- "Make 20 flash cards from the Cell biology page in my Biology study space."
- "Explain the Checkout flow diagram on our board. What happens if a payment is declined?"
- "Review our architecture diagram and tell me what's missing."
- "Plan the work to launch our newsletter on the todo board." The assistant suggests a list first and adds the items once you agree.

## Disconnecting

**Account → Access tokens** lists every assistant you've connected under **Connected apps**. Click **Disconnect…** to cut one off straight away. Personal tokens are listed under **Your tokens**, each with **Revoke…**.

If signing in fails or loops, disconnect the app there, remove SandHouse from your assistant, and add it again. Report anything else in the repository's [issues](https://github.com/Retomodo/sandhouse-mcp-server/issues).
