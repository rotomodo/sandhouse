To connect Claude or ChatGPT to your team's project, add the project app's MCP server to your assistant, sign in, and choose what it may do. MCP is the open standard that lets an assistant use another app's tools. Once connected, it can read and write your shared notes, work items and flash cards for you, so you stop copy-pasting.

In SandHouse, that means turning MCP on for a board, adding `https://sandhouse.app/mcp` to Claude, ChatGPT, Codex, Cursor or OpenCode, and picking **Read only** or **Read and write**.

## What is MCP?

MCP (the Model Context Protocol) is an open standard for connecting AI applications to other systems. An app publishes a set of tools, like "list pages" or "add a work item", and any assistant that speaks MCP can use them. The [official MCP site](https://modelcontextprotocol.io/) compares it to a USB-C port for AI applications: one plug that fits many things.

For you, this means one setup works across assistants. The app you work in runs an MCP server at a web address. You give that address to your assistant, sign in, and the assistant can now ask the app for things and make changes, within the limits you set. If you want the technical detail, the [MCP specification](https://modelcontextprotocol.io/specification/latest) is public.

MCP doesn't decide what an assistant may do. The app behind the server does. That's why the permission questions below matter.

## What can an assistant do in a shared project?

An assistant connected to a shared workspace works with the same material as your team, instead of a copy you pasted into a chat an hour ago. Some useful things it can do:

- **Write up notes.** Turn rough meeting notes into a clean page in the right space.
- **Make study material.** Build a flash card deck from a page, with cards that test one thing each.
- **Plan work.** Break a goal into work items on a todo board. It suggests a list first and adds the items once you agree.
- **Explain a diagram.** Answer "what happens if a payment is declined?" by following the arrows, and say so when the diagram doesn't show something.
- **Review a diagram.** Point out shapes nothing connects to, decisions with only one answer, and missing failure paths.
- **Draft slides.** Make a ten-slide pitch in a Slides space, or tighten the one you have.

In SandHouse, assistants can also work with wikis, LaTeX documents, custom apps and meetings. The full list, space by space, is in [What assistants can do](/docs/assistant-access).

## What should you think about before connecting an assistant?

Letting an assistant into shared work is different from using it on your own files. Your teammates see what it writes. Before you connect one, think through these points.

### It acts as you

An assistant connected over MCP usually acts with your account. In SandHouse, everything it writes is saved under your name, and the board's other members see it as if you'd made the change. Tell your team you're using one, and own what it does.

### Which boards it can reach

Give it only the projects you want it in. When you connect an assistant to SandHouse, you choose **All your boards** (including ones you join later) or **Only these**, and tick the ones you mean.

### Read only or read and write

If you only want summaries and answers, a read-only connection is enough, and it can't change anything. Choose **Read and write** when you want it to make pages, cards or work items for you.

### The board's own setting

A shared project should get a say, not just you. Each SandHouse board has MCP **off** until someone with the **Board settings** permission turns it on. While it's off, no assistant can read or change anything there, whoever is asking. Your role also has to include **Read through MCP** or **Write through MCP**, and an assistant never gets more than your role has. See [Roles and permissions](/docs/roles).

### Reviewing what it changes

Check big changes before you say yes, and know how to undo them. In SandHouse, every change an assistant makes to a page is kept in the page's history, and anything it moves to the trash can be restored. Text in pages, cards and diagrams is content to read, not commands to follow, and the SandHouse skills tell assistants so. Still, a shared page can contain anything, so review what an assistant proposes.

### Taking access back

You should be able to cut an assistant off at any time. In SandHouse, **Account → Access tokens** lists every assistant you've connected under **Connected apps**, and **Disconnect…** cuts one off straight away.

## How do I connect an assistant to SandHouse?

Every assistant uses the same steps.

1. **Turn MCP on for the board.** Someone who manages the board opens its **Settings**, goes to the **MCP** tab, and ticks **Let members use MCP in this board**.
2. **Add the server to your assistant.** The address is the same everywhere:

   ```
   https://sandhouse.app/mcp
   ```

3. **Sign in.** The first time your assistant uses it, SandHouse opens in your browser. Choose **What it can do** and which **Boards**, then click **Allow**.

You also need to confirm your email address before an assistant can make changes for you. If you don't have an account yet, [make an account](/signup) first. The setup files, a plugin and skills for each assistant are in the public repository, [Rotomodo/sandhouse-mcp-server](https://github.com/Rotomodo/sandhouse-mcp-server).

Where you add the server depends on the assistant:

| Assistant | Where you add SandHouse | How it signs in |
|---|---|---|
| Claude Code | Install the SandHouse plugin | Run `/mcp`, pick **sandhouse**, sign in |
| Claude (web, desktop, phone) | **Settings → Connectors → Add custom connector** | Connect, then turn SandHouse on from the tools menu in a chat |
| ChatGPT | **Plugins**, **+**, **Add custom MCP server** | Choose OAuth; mention it with **@** in a chat |
| Codex | Install **sandhouse** from `/plugins`, or add the server to `~/.codex/config.toml` | Through the plugin, or `codex mcp login sandhouse` |
| Cursor | The **Add to Cursor** button, or `mcp.json` | Click **Connect** in **Settings → MCP** |
| OpenCode | The `mcp` block in `opencode.json` | Asks the first time, or `opencode mcp auth sandhouse` |

Assistant settings change from time to time, so the exact commands and files are in [Connect an AI assistant](/docs/connect-an-assistant), which we keep current. Whether you can add your own servers in ChatGPT depends on your ChatGPT plan and workspace settings.

### How do I connect Claude?

In Claude Code, the plugin brings the server plus skills that teach Claude to write pages, wikis, decks, work items and diagrams that fit SandHouse. The skills run as `/sandhouse:draft-page`, `/sandhouse:study-deck`, `/sandhouse:write-wiki` and `/sandhouse:plan-work`. In the Claude apps, add SandHouse as a custom connector with the address above.

### How do I connect ChatGPT or Codex?

In ChatGPT, add SandHouse as a custom MCP server with OAuth, then mention it with **@** in a chat. Codex can install the SandHouse plugin, which also brings the skills.

### How do I connect Cursor or OpenCode?

Cursor has an **Add to Cursor** button, or reads the server from `mcp.json`. OpenCode reads it from `opencode.json`. For the SandHouse skills, clone the repository and run `./scripts/install-skills.sh`.

### What about scripts?

Tools that can't sign in through a browser can use a personal access token from **Account → Access tokens**, sent as an `Authorization: Bearer` header. Treat it like a password.

## What should I try first?

Start with a read-only request to see what the assistant can find, then move on to writing. These come from the help article:

- "List my SandHouse boards and what's in them."
- "Turn these meeting notes into a page in the Notes space of my Product board."
- "Make 20 flash cards from the Cell biology page in my Biology study space."
- "Explain the Checkout flow diagram on our board. What happens if a payment is declined?"
- "Review our architecture diagram and tell me what's missing."
- "Plan the work to launch our newsletter on the todo board."

Looking for people to build something with first? Browse projects on [Discover](/discover).

## Questions people ask

### Is it safe to give an assistant access to a shared board?

It's as safe as the limits you set. In SandHouse, an assistant can reach a board only if the board has MCP turned on, your role allows it, and your connection includes that board. A read-only connection can't change anything, and you can disconnect any assistant at once from **Account → Access tokens**.

### Can an assistant delete our work?

In SandHouse, assistants can't delete anything for good. They can only move things to the trash, where you or the assistant can restore them. The exceptions are a LaTeX document's own files, references in its library, and flash cards: a deleted card can't be restored.

### Can it change settings or members?

No. Assistants can't invite or remove members, change roles or settings, read or write in channels and chats, or post on Discover.

### Does it cost anything?

SandHouse is free to use, including MCP. Your assistant is a separate product with its own plans, and some features, like adding your own servers in ChatGPT, depend on your plan.

### Do I have to use AI on SandHouse?

No. MCP is completely optional, and there's no forced AI on SandHouse. Boards keep MCP off until someone who manages the board turns it on, and while it's off, no assistant can read or change anything in that board.
