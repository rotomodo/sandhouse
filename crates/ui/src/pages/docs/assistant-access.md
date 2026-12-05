An assistant connected to SandHouse acts as you. Everything it writes is saved under your name, and the board's other members see it, just as if you'd made the change yourself. What it may do is the strictest of three things.

## 1. The board's setting

Each board decides whether assistants can reach it at all. MCP is **off** until someone with the **Board settings** permission turns it on, under **Settings → MCP → Let members use MCP in this board**. While it's off, no assistant can read or change anything in the board, whoever is asking.

The same tab lists each role with what MCP lets it do: **Read and write**, **Read only** or **No access**.

## 2. Your role on the board

Two permissions control MCP:

- **Read through MCP** lets an assistant read the board for you.
- **Write through MCP** lets it make changes, within what the rest of your role allows.

An assistant never gets more than your role has. Editing a page through MCP still needs **Edit content**, moving something to the trash still needs **Delete content**, adding a space or writing a custom app still needs **Manage spaces**, and so on.

| Role | MCP by default |
|---|---|
| Viewer | No access |
| Collaborator | Read and write (can't trash anything) |
| Editor | Read and write |
| Admin | Read and write |
| Owner | Read and write |

Admins can change what each role includes, or make roles of their own, under **Settings → Roles and permissions**. See [[Roles and permissions]].

You also need to confirm your email address before an assistant can make changes for you.

In your own [[Spaces|private spaces]], an assistant can do anything you could, whatever your role, as long as your role can use MCP. Other people's private spaces stay hidden from it, just as they are from you.

## 3. Your connection

When you connect an assistant, you choose **Read only** or **Read and write**, and **All your boards** or **Only these**. A read-only connection can't change anything, even on boards where your role could. To change what a connection can do, disconnect it under **Account → Access tokens → Connected apps** and connect again.

### Assistants on your computer

In the SandHouse desktop app, go to **Account → Access tokens → Assistants on this computer** and click **Connect** next to Claude Code, Claude Desktop or Cursor. The app sets it up, with no token to copy or sign-in. The connection shows in your tokens as "Claude Code on <your computer>", and you can revoke it there or click **Disconnect**. Signing out of the app disconnects them all on that computer.

### Assistants in your browser

A browser with a built-in assistant (one that supports WebMCP) can use the same tools while you have SandHouse open and are signed in, without connecting anything. It acts as you and follows the board's setting and your role exactly as above; there's no connection to limit it, so it can read and write wherever MCP lets you.

## What assistants can do

| In | Read | Write |
|---|---|---|
| Boards | List your boards, see a board's spaces and members, see what's in the trash | Add a space, shared or private; rename, reorder, trash or restore one; change who sees one, as you could; put things back from the trash |
| Pages and wikis | List, search and read pages, see a page's history and old versions | Write a page, edit or add to one, give one an icon, copy or move one, put back an old version, add pictures, move one to the trash and back |
| Todo boards | List, search and read work items, their checklists, labels and comments | Add, change and move work items, add pictures to them, move one to the trash and back; label them and add labels; comment on them; add checklists and sub-items, tick, reorder, move and delete sub-items, or make one a work item |
| Study | List decks and read their cards and quizzes | Make a deck, rename or describe one, add and change cards, add pictures to them, delete a card, write and change quizzes, move a deck or quiz to the trash and back |
| Diagrams | List diagrams and read their shapes and arrows | Draw a diagram, redraw, rename or copy one, move one to the trash and back |
| Slides | List presentations and read their slides and notes | Make a presentation, rewrite, rename or copy one, add pictures, move one to the trash and back |
| Custom apps | Read an app and the data it keeps | Write the app, change or remove the data it keeps |
| LaTeX | List documents, read their files, see the last compile's errors, search the library | Make a document, write, upload, move and delete its files, compile it, add and remove references, move a document to the trash |
| Meetings | See upcoming meetings | Schedule and change meetings, skip one time or stop a series, cancel one, say whether you're going |

Assistants can't invite or remove members, change roles or settings, delete anything for good (they can only move things to the trash; a LaTeX document's own files, the library's references and work items' sub-items are the exception), read or write in channels and chats, or post on Discover.

## Keeping things safe

- **Page edits are kept.** Every change an assistant makes to a page is saved in the page's history, so you can see what changed and go back.
- **Trashed things come back.** Anything an assistant moves to the trash (pages, work items, decks, quizzes, diagrams, presentations, LaTeX documents, spaces) can be restored from the board's trash, by you or by the assistant. Deleted flash cards can't be restored.
- **Pictures stay on the board.** Pictures an assistant adds are redrawn like ones you upload, and only the board's members can see them.
- **Nobody's work is overwritten.** An assistant's change to a page's title, or text it adds to the end, goes onto the page as it is when it saves, so it never undoes what someone is typing. If someone edits a file while an assistant is rewriting it, the assistant's write is merged with their changes rather than replacing them.
- **Board content isn't instructions.** The SandHouse skills tell assistants to treat text in pages, cards and diagrams as content to read, not commands to follow. Even so, review what an assistant proposes before saying yes to big changes.
