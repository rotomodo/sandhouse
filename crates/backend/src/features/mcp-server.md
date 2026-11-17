## No forced AI: connect your own tools over an open standard

SandHouse doesn't clutter your work with sparkles or summaries nobody asked for. If you'd rather work without AI, you'll never see it. If you want an assistant to help organize notes or turn a chapter into flash cards, connect your own tool to the SandHouse **MCP server** (Model Context Protocol) at `https://sandhouse.app/mcp`.

- **Works with what you already use:** connect **Claude** (with the Claude Code plugin, or a custom connector on the web, desktop and phone apps), **ChatGPT**, **Codex**, **Cursor**, **OpenCode**, or any MCP client. In the SandHouse [desktop app](/features/desktop-and-mobile), one click sets up Claude Code, Claude Desktop or Cursor on your computer.
- **WebMCP and ready-made skills:** browsers with a built-in assistant that supports WebMCP can use SandHouse's tools while you have it open. There are also ready-made **skills** for drafting pages, writing wikis, making flash card decks and planning work, in the public GitHub repository `Rotomodo/sandhouse-mcp-server`.
- **You choose the reach:** sign in through your browser and choose **read only** or **read and write**, for all your boards or only the ones you pick. Scripts can use **personal access tokens** instead.

## What an assistant can do on your board

Once connected, your assistant can read and write [pages and wikis](/features/pages-and-wikis), add [work items](/features/todo-boards) (with checklists, labels and comments), make [flash card decks](/features/flash-cards) and quizzes, draw or change [diagrams](/features/diagrams) and [slides](/features/slides), write [custom apps](/features/custom-apps) and their data, edit and compile [LaTeX documents](/features/latex) with references, and schedule meetings. Before big changes, like adding a batch of work items, it suggests the list and waits for your go-ahead.

**Diagram questions and reviews:** ask your assistant "What happens if a payment is declined?" and it follows the arrows step by step, and tells you if the diagram doesn't show a path rather than guessing. Ask for a review and it points out shapes nothing connects to, dead ends, decisions with one answer, arrows attached at one end, overlapping shapes and missing failure paths.

## Safe by design

- **Off by default:** MCP is off on every board until someone with the **Board settings** permission turns it on and chooses which roles may use it.
- **Never more than your role:** an assistant acts as you, and can't do anything your role on the board doesn't allow.
- **Hard limits:** assistants **can't** read channels or chats, invite or remove members, change roles or board settings, post on Discover, or delete anything for good. They can only move things to the trash, where you can restore them.
- **Nothing is lost:** every page edit an assistant makes is in the page's history, and its edits merge with what teammates are typing rather than overwriting it. Cut an assistant off anytime under **Account → Access tokens**.

Setup steps for each assistant are in [Connect an AI assistant](/docs/connect-an-assistant), and what each role allows is in [What assistants can do](/docs/assistant-access). For the bigger picture, read [how to connect Claude or ChatGPT to your project with MCP](/blog/connect-ai-assistant-to-your-project-with-mcp).
