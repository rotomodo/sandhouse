Pages are for what should outlast the chat: notes, plans, meeting minutes, docs. A **pages** space holds pages that nest inside each other. A **wiki** holds pages that link to each other and read like a docs site, and it can be published for anyone to read.

## Write a page

Click **New page**. Use **Add subpage** (or **Add a page inside**) to put one page inside another. Drag pages in the side list to reorder or nest them.

To give a page an icon, point at the title and click **Add icon** above it, then pick an emoji: browse them by group, or search by name. It shows by the page's title in the side list, in the page's path and in the wiki. Click the emoji to change it, or **Remove icon** to go back to the plain page icon. Changing the icon isn't an edit: it doesn't show in the page's history.

Pages are written in Markdown, but you don't need to know it. What you type shows formatted as you type it: `## ` makes a heading, `**bold**` turns bold, and the marks stay hidden except where your cursor is, so you can still change them. Your changes save as you type: the page says **Saving…**, then **Saved**.

- Type **/** at the start of a line or after a space for commands: headings, bulleted, numbered and to-do lists, quotes, code blocks, tables, dividers, equations, emoji and templates. Keep typing to narrow the list, and press Enter to pick.
- Emoji: **/emoji** opens a list to search by name, or type a colon and a couple of letters, like `:ta`, and pick from what comes up. A whole shortcode closed with a colon, like `:tada:`, turns into 🎉 as you type it.
- Select text and right-click to format it.
- Shortcuts: Ctrl/Cmd+B for bold, I for italic, K for a link, E for an equation.
- Code blocks are coloured by language: name it after the opening fence, like ` ```python ` or ` ```rust `. Most common languages are known.
- Diagrams: a code block named `mermaid` is drawn as a [Mermaid](https://mermaid.js.org) diagram once your cursor leaves it. Flowcharts, sequence, state, class and ER diagrams and XY charts can be drawn; click a diagram to change its code. In a PDF it shows as its code.
- Enter in a list starts the next item (with a fresh box in a to-do list). Enter on an empty item ends the list, or in a list inside another, steps out to the outer one.
- To-do items show a box to tick, and equations, pictures and links show as they will when the page is read: click one to change it. Ctrl/Cmd+click follows a link.
- Tables: **/table** makes one, and a table shows as a grid to type in, like a spreadsheet. Tab and Enter move between cells, and Shift+Enter starts a new line inside a cell. Drag the edge of a column's heading to make it wider or narrower (double-click the edge to let every column size itself again); pages show it at that width too. The **+** on the right adds a column and the one below adds a row, and the handle at a row's left drags it somewhere else. The **▾** on a column's heading (or right-click on any cell) sorts the rows by that column, adds, moves or deletes rows and columns, or turns the column into checkboxes. **Edit as Markdown** in that menu shows the table's text instead.
- **/** works in a table's cells too, for what fits in one: bold, italic, strikethrough, code, links, inline equations, emoji, and in an empty cell, a checkbox.
- A cell that's just `[ ]` or `[x]` is a checkbox: tick it with a click. Handy for a reading list: a column of titles, one of authors, and one of checkboxes for what you've read, sorted however you like.
- Sorting puts numbers in order by value and text A to Z (so "Part 2" comes before "Part 10"), with empty cells last. It changes the order the rows are saved in, so the table reads sorted everywhere, public wikis included.
- Equations: `$E = mc^2$` in a line, or `$$…$$` on a line of its own.
- Links to other things on the board: **/link** (or **Link to a page**) and start typing a name to find a page, wiki page, work item, diagram, deck or presentation. The link shows its title, and keeps up if it's renamed. **Web link** is for addresses elsewhere.
- **/embed** shows one of those in the page itself, on a line of its own: a diagram's drawing, a presentation's first slide, a deck's size, a work item's state, or a page's first lines. Its title at the top opens it. The search also finds public diagrams, presentations and decks on your other boards.
- Pictures: **/image** uploads one from your device (JPEG, PNG, WebP or GIF, up to 8 MB) and puts it on a line of its own. Only the board's members can see it, and on a public wiki, anyone reading the page it's in. It works in work items' descriptions and flash cards too. A picture elsewhere on the web goes in as Markdown, `![what it shows](https://…)`.

Each page's **⋯** menu has **Rename**, **Duplicate**, **New page from template…**, **Use as template**, **Visibility…** and **Move to trash**. Right-click a page in the side panel or the pages list to open it there.

## Templates

Any page can be a template: open its **⋯** menu and choose **Use as template**. It stays where it is, marked with a small template sign in the side panel and **Template** under its title, and you keep editing it like any page. Put templates wherever suits you, in a page of their own called "Templates" if you like; nothing is made for them.

- **New page from template…** in a page's **⋯** menu makes the new page inside that page; in a space's **⋯** menu, at the top of the space. Pick a template from any space on the board you can see, and the new page opens.
- The new page is a copy of the template, with its icon and the pages inside it. `{{date}}`, `{{time}}` and `{{me}}` in its title and text become today's date, the time and your name, so a template called `Standup {{date}}` makes "Standup 2026-11-01". Copies aren't templates themselves.
- **/template** in a page puts a template's text in where you are: type a few letters of its name and pick it. It goes in after the paragraph you're in, with its placeholders filled in.
- **Stop using as template** in its **⋯** menu makes it a plain page again. Pages already made from it stay as they are.

## Who sees a page

A page is seen by everyone who sees its space, unless you limit it to fewer: open its **⋯** menu and choose **Visibility…**. The pages inside it go with it.

- **Not public**: in a public wiki, keeps the page off the public site while the board's members still see it, for drafts and notes for yourselves.
- **Chosen people**: only the people you tick, plus you and whoever added the page. Inside a space or page only some people see, you choose among them.
- **Only you**: nobody else sees it. Only whoever added the page can do this.
- **Same as what it's in** takes the limit away.

You can only pick something narrower than what the page is in, so there's no **Visibility…** in a private space, or inside a page only one person sees. Limited pages show a lock in the side panel, and a badge under their title that opens the same choice. Limiting someone else's page takes the **Manage spaces** permission (**Publish spaces** will do for **Not public**). Links to a limited page from a page more people see show as **No longer visible**.

## Edit together

Several people can edit a page at once, even the same line, without losing each other's work. What you type goes out as you type, and others' typing shows up in your page as they make it. Their changes land around your cursor without moving it. What each of you wrote is in the page's history.

If you lose your connection, keep typing: the page says your changes are saved on this device, and sends them when it's back. Close the tab before then and they go the next time you open the page on that device.

## Who sees a link

A link or embed only ever shows what everyone who can read the page could already open. So you can link to things that are at least as visible as the page you're writing: a page in a private space can link to your own private pages, the board's, and anything public; a page in a space for chosen members can link to spaces those members can all see (the board's, a space whose members include all of them) and anything public; a page the whole board sees can link to the board's and anything public; a public wiki only to what's public, from any board. **/link** and **/embed** only offer what fits. If something you linked to is later moved to the trash, deleted, or hidden from some of the page's readers, the link says **No longer visible** instead of its title. Before you change who sees a space, its settings say how many pages link to what's in it and would show that.

Flash cards can have links and embeds too: **/link** and **/embed** work when you write a card.

## History

Every page keeps its earlier versions. Open **History** to see them, newest first. Each stretch of someone's editing is one version. **Changes** shows what was added and removed, and **Preview** shows the page as it was. **Restore this version** puts the page back. What it said before stays in the history too, so nothing is lost.

## Export to PDF

The download button at the top of a page saves it as a PDF: its title, when it was last edited, and what it says, with its tables, code, equations and pictures from the web (pictures uploaded with **/image** show as their description for now). Links in it still work, and links to other wiki pages go to those pages. To print a page, open the PDF and print that. It's there on wiki pages too, and on a public wiki for anyone reading it.

## Wikis

A wiki's pages are written the same way: if you can edit the wiki, click anywhere on a page and type. Everyone else on the board reads them like a docs site: the wiki's pages down the side, the headings of the page you're on under **On this page**, the pages that link to it under **Linked from**, and **Previous** and **Next** at the bottom. On a public wiki, **Public** at the top of a page opens it in a new tab as anyone with the link sees it.

A wiki opens on its **home page**, marked with a house in the side panel: the place for what the wiki is for, a summary, and links to its main pages. A new wiki starts with one called "Home", ready to write. To make another page the home page, open its **⋯** in the side panel and choose **Set as wiki home** (needs **Manage spaces**). A wiki without a home page, or whose home page is in the trash, opens on its first page instead.

The home page has a search box at the top that looks through the wiki's titles and what its pages say, and shows a line from each page around the words it found. Press Enter to open the first. It's there for editors, for the board's readers, and on a public wiki for anyone, where it only finds what's public.

Link one wiki page to another by its title in double brackets:

- `[[Getting started]]` links to the page called "Getting started".
- `[[Getting started|start here]]` shows "start here" as the link's text.

A link to a page that doesn't exist yet shows as missing until someone writes that page.

## Make a wiki public

Open the wiki's **⋯ → Visibility** and choose **Public**. Anyone with the link can then read it, signed in or not, and search engines can find it. Only the board's members can edit it. Use **⋯ → Share public link** to send it to someone.

Publishing needs the **Publish spaces** permission (admins and the owner, by default). Diagrams, slides and study spaces can be public too; plain pages and todo boards can't. See [[Spaces]].
