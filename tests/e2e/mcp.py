"""End-to-end check of the MCP server (docs/guides/mcp.md): every tool, and
who may do what, against a running server and the dev stack's database.

It makes its own users, boards and tokens straight in the database (users
`e2e_*` with `@mcp-e2e.test` addresses) and deletes them when it's done,
even if a check fails. Deleting them also checks that accounts owning
boards full of spaces delete cleanly.

    python3 tests/e2e/mcp.py http://localhost:8035
    python3 tests/e2e/mcp.py <url> --keep     # leave them, print a token
    python3 tests/e2e/mcp.py <url> --cleanup  # then remove them

Needs the dev stack's database container (`ant_dev_db`) and Python 3.10+.
"""
import hashlib, http.client, json, secrets, subprocess, sys, urllib.parse, uuid

BASE = sys.argv[1].rstrip("/")
KEEP = "--keep" in sys.argv
CLEANUP_ONLY = "--cleanup" in sys.argv
HOST = urllib.parse.urlsplit(BASE).netloc
TAG = "mcp-e2e"
FAILED = []


def sql(query):
    out = subprocess.run(
        ["docker", "exec", "-i", "ant_dev_db", "psql", "-U", "ant", "-d", "ant", "-qAt", "-v", "ON_ERROR_STOP=1"],
        input=query, capture_output=True, text=True,
    )
    if out.returncode:
        raise SystemExit("SQL failed: " + out.stderr)
    return out.stdout.strip()


def cleanup():
    # Deleting the users deletes their boards and everything in them, which
    # is also a check of migration 20261030000001.
    sql(f"DELETE FROM users WHERE email LIKE '%@{TAG}.test';")


def check(label, ok, extra=""):
    print(("PASS " if ok else "FAIL ") + label + (f"  [{str(extra)[:300]}]" if not ok and extra != "" else ""))
    if not ok:
        FAILED.append(label)


def fetch(method, path, body=None, headers=None):
    conn = http.client.HTTPConnection(HOST, timeout=30)
    conn.request(method, path, body=body, headers=headers or {})
    r = conn.getresponse()
    return r.status, {k.lower(): v for k, v in r.getheaders()}, r.read().decode()


class Client:
    def __init__(self, token):
        self.token = token
        self.n = 0

    def rpc(self, method, params=None):
        self.n += 1
        body = json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params or {}})
        s, _, text = fetch("POST", "/mcp", body, {"Content-Type": "application/json", "Authorization": "Bearer " + self.token})
        assert s == 200, (s, text)
        return json.loads(text)

    def call(self, name, **args):
        reply = self.rpc("tools/call", {"name": name, "arguments": args})
        if "error" in reply:
            return False, reply["error"]["message"]
        result = reply["result"]
        if result["isError"]:
            return False, result["content"][0]["text"]
        return True, result.get("structuredContent", result["content"][0]["text"])

    def ok(self, label, name, **args):
        ok, data = self.call(name, **args)
        check(label, ok, data)
        return data if ok else {}

    def refused(self, label, name, expect, **args):
        ok, data = self.call(name, **args)
        check(label, not ok and expect.lower() in str(data).lower(), data)

    def tool_names(self):
        return {tool["name"] for tool in self.rpc("tools/list")["result"]["tools"]}


class Browser(Client):
    """The website's own session, as its WebMCP tools call (`/api/webmcp`)."""

    def __init__(self, uid):
        super().__init__(None)
        raw = secrets.token_urlsafe(32)
        digest = hashlib.sha256(raw.encode()).hexdigest()
        sql(f"INSERT INTO sessions (token_hash, user_id, expires_at) VALUES (decode('{digest}', 'hex'), '{uid}', now() + interval '1 day');")
        self.cookie = "ant_session=" + raw

    def headers(self, **more):
        origin = urllib.parse.urlsplit(BASE)
        return {"Content-Type": "application/json", "Origin": f"{origin.scheme}://{origin.netloc}", "Cookie": self.cookie, **more}

    def rpc(self, method, params=None):
        self.n += 1
        body = json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params or {}})
        s, _, text = fetch("POST", "/api/webmcp", body, self.headers())
        assert s == 200, (s, text)
        return json.loads(text)


def user(name, verified=True):
    uid = str(uuid.uuid4())
    sql(f"INSERT INTO users (id, username, email, email_verified) VALUES ('{uid}', '{name}', '{name}@{TAG}.test', {str(verified).lower()});")
    return uid


def token(uid, access="write", boards=None, name="e2e"):
    raw = "sh_pat_" + secrets.token_urlsafe(32)
    digest = hashlib.sha256(raw.encode()).hexdigest()
    boards_sql = "NULL" if boards is None else "ARRAY[" + ",".join(f"'{b}'::uuid" for b in boards) + "]"
    sql(f"""INSERT INTO api_tokens (user_id, name, token_hash, prefix, access, board_ids)
            VALUES ('{uid}', '{name}', decode('{digest}', 'hex'), '{raw[:12]}', '{access}', {boards_sql});""")
    return Client(raw)


def board(owner, name, mcp=False):
    bid = str(uuid.uuid4())
    sql(f"""INSERT INTO boards (id, owner_id, name, mcp_enabled) VALUES ('{bid}', '{owner}', '{name}', {str(mcp).lower()});
            INSERT INTO board_members (board_id, user_id, role, joined_at) VALUES ('{bid}', '{owner}', 'owner', now());""")
    return bid


def join(bid, uid, role="collaborator", custom=None):
    custom_sql = "NULL" if custom is None else f"'{custom}'"
    sql(f"INSERT INTO board_members (board_id, user_id, role, custom_role_id, joined_at) VALUES ('{bid}', '{uid}', '{role}', {custom_sql}, now());")


def page_text(title, body="", emoji=None, template=False):
    """A page's file (.smd): Markdown under a header."""
    head = "---\ntitle: " + json.dumps(title) + "\n"
    if emoji:
        head += "emoji: " + json.dumps(emoji) + "\n"
    if template:
        head += "template: true\n"
    return head + "---\n" + body


def page_body(reply):
    """A page's Markdown, from read_file or create_file: its text after the header."""
    text = reply.get("content", "") if isinstance(reply, dict) else ""
    return text.split("\n---\n", 1)[1] if "\n---\n" in text else text


def add_page(client, label, board_id, space_id, title, body="", **more):
    return client.ok(label, "create_file", board_id=board_id, space_id=space_id, kind="smd", content=page_text(title, body), **more)


def append(client, label, board_id, page_id, more):
    """Adds `more` to the end of a page: read, then written whole from that version."""
    ok, read = client.call("read_file", board_id=board_id, file_id=page_id)
    if not ok:
        check(label, False, read)
        return {}
    return client.ok(label, "write_file", board_id=board_id, file_id=page_id, version=read["version"],
                     content=read["content"].rstrip("\n") + "\n\n" + more)


def content(reply):
    """A file's text from read_file or create_file, as JSON (every kind but pages is)."""
    try:
        return json.loads(reply.get("content") or "{}")
    except (AttributeError, ValueError):
        return {}


if CLEANUP_ONLY:
    cleanup()
    print("cleaned up")
    sys.exit(0)

cleanup()
try:
    owner = user("e2e_owner")
    collab = user("e2e_collab")
    viewer = user("e2e_viewer")
    reader = user("e2e_reader")
    unverified = user("e2e_unverified", verified=False)
    outsider = user("e2e_outsider")

    b1 = board(owner, "MCP e2e board")
    b2 = board(owner, "MCP e2e other board", mcp=True)
    join(b1, collab)
    join(b1, viewer, "viewer")
    join(b1, unverified)
    role_id = str(uuid.uuid4())
    sql(f"""INSERT INTO board_custom_roles (id, board_id, name, permissions)
            VALUES ('{role_id}', '{b1}', 'Reader+', ARRAY['content.edit', 'mcp.read']);""")
    join(b1, reader, "collaborator", custom=role_id)

    O = token(owner)
    O_read = token(owner, "read")
    O_b2 = token(owner, "write", [b2])
    C = token(collab)
    V = token(viewer)
    R = token(reader)
    U = token(unverified)
    X = token(outsider)

    # --- Protocol ----------------------------------------------------------
    init = O.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}})
    check("initialize answers with instructions", "instructions" in init["result"])
    all_tools = O.tool_names()
    read_tools = O_read.tool_names()
    check("write token sees write tools", {"create_file", "write_file", "set_app", "compile_latex_doc"} <= all_tools)
    check("read-only token sees no write tools", not ({"create_file", "write_file", "edit_file", "duplicate_file", "move_file", "trash_file",
                                                       "restore_file_version", "compile_latex_doc"} & read_tools), read_tools)
    check("read-only token still sees reading tools", {"list_boards", "list_files", "read_file", "file_history", "read_file_version",
                                                       "list_references"} <= read_tools)
    file_tools = {"list_files", "read_file", "write_file", "edit_file", "create_file", "duplicate_file", "move_file", "trash_file",
                  "restore_file", "file_history", "read_file_version", "restore_file_version"}
    per_kind = {"list_decks", "get_deck", "create_deck", "add_cards", "update_card", "create_quiz", "trash_deck",
                "list_diagrams", "get_diagram", "create_diagram", "update_diagram", "rename_diagram", "duplicate_diagram",
                "trash_diagram", "restore_diagram", "list_presentations", "get_presentation", "create_presentation",
                "update_presentation", "rename_presentation", "duplicate_presentation", "trash_presentation", "restore_presentation",
                "list_pages", "read_page", "create_page", "update_page", "trash_page", "duplicate_page", "move_page", "restore_page",
                "page_history", "read_revision", "restore_revision", "list_latex_docs", "get_latex_doc", "create_latex_doc",
                "read_latex_file", "write_latex_file", "move_latex_file", "delete_latex_file", "trash_latex_doc"}
    check("pages, decks, quizzes, diagrams, presentations and LaTeX are files: the file tools, not a tool per kind",
          file_tools <= all_tools and not (per_kind & all_tools), all_tools & per_kind)

    # --- MCP off on the board ----------------------------------------------
    ok, data = O.call("list_boards")
    mine = {b["id"]: b for b in data["boards"]} if ok else {}
    check("list_boards shows MCP off on the board", mine.get(b1, {}).get("mcp") == "off" and mine[b1]["can_read"] is False, mine.get(b1))
    O.refused("get_board refused while MCP is off", "get_board", "MCP is off", board_id=b1)
    O.refused("create_space refused while MCP is off", "create_space", "MCP is off", board_id=b1, kind="pages")

    # Turning it on through the board's own setting needs board.settings.
    sql(f"UPDATE boards SET mcp_enabled = true WHERE id = '{b1}';")
    ok, data = O.call("list_boards")
    mine = {b["id"]: b for b in data["boards"]}
    check("list_boards shows MCP on and writable", mine[b1]["mcp"] == "on" and mine[b1]["can_write"] is True, mine[b1])

    # --- Owner writes every kind of space ------------------------------------
    spaces = {}
    for kind in ["pages", "todo", "wiki", "study", "diagram", "slides", "app", "latex"]:
        spaces[kind] = O.ok(f"owner adds a {kind} space", "create_space", board_id=b1, kind=kind).get("id")
    O.refused("unknown space kind refused", "create_space", "kind is one of", board_id=b1, kind="spreadsheet")
    got = O.ok("get_board lists the spaces", "get_board", board_id=b1)
    check("get_board has all eight spaces", len(got.get("spaces", [])) == 8, got.get("spaces"))
    check("get_board lists members and permissions", "mcp.write" in got.get("your_permissions", []) and len(got.get("members", [])) >= 4)

    # Pages (.smd): Markdown under a header, files like every other kind.
    page = add_page(O, "create a page", b1, spaces["pages"], "Launch plan", "# Launch\n\nWe ship in **November**.")
    child = add_page(O, "create a child page", b1, spaces["pages"], "Budget", "About $500.", parent_id=page.get("id"))
    check("child page nests", child.get("parent_id") == page.get("id"), child)
    O.refused("page into a todo space refused", "create_file", "this needs", board_id=b1, space_id=spaces["todo"], kind="smd", content=page_text("x"))
    O.refused("parent from another space refused", "create_file", "no such page", board_id=b1, space_id=spaces["wiki"], kind="smd",
              content=page_text("x"), parent_id=page.get("id"))
    O.refused("a header that isn't closed refused", "create_file", "header", board_id=b1, space_id=spaces["pages"], kind="smd",
              content="---\ntitle: x\nbody")
    append(O, "append to a page", b1, page.get("id"), "Venue booked.")
    read = O.ok("read the page", "read_file", board_id=b1, file_id=page.get("id"))
    body = page_body(read)
    check("read_file gives the page's Markdown and a link", body.startswith("# Launch") and body.endswith("Venue booked.")
          and "/pages/" in (read.get("url") or ""), read)
    O.ok("edit a page", "edit_file", board_id=b1, file_id=page.get("id"), old_string="Venue booked.", new_string="Venue booked. Caterer booked.")
    O.ok("give it an icon, from the version first read", "write_file", board_id=b1, file_id=page.get("id"), version=read.get("version"),
         content=page_text("Launch plan", body, emoji="🚀"))
    merged = O.ok("read the page again", "read_file", board_id=b1, file_id=page.get("id"))
    check("a page written from an older version keeps what changed since", "Caterer booked." in page_body(merged)
          and 'emoji: "🚀"' in merged.get("content", ""), merged.get("content"))
    files = O.ok("list the pages space", "list_files", board_id=b1, space_id=spaces["pages"]).get("files", [])
    paths = {f.get("id"): f.get("path", "") for f in files}
    check("pages listed by path, a child in its parent's folder", len(files) == 2 and paths.get(page.get("id"), "").endswith("/Launch plan.smd")
          and paths.get(child.get("id"), "").endswith("/Launch plan/Budget.smd"), files)
    template = add_page(O, "write a template page", b1, spaces["pages"], "Meeting notes", "Notes by {{me}} on {{date}}.")
    O.ok("mark it a template", "edit_file", board_id=b1, file_id=template.get("id"), old_string='title: "Meeting notes"\n',
         new_string='title: "Meeting notes"\ntemplate: true\n')
    made = O.ok("make a page from the template", "create_file", board_id=b1, space_id=spaces["pages"], kind="smd", template_id=template.get("id"))
    check("placeholders filled in, and the copy isn't a template", "{{me}}" not in made.get("content", "{{me}}")
          and "e2e_owner" in made.get("content", "") and "template: true" not in made.get("content", ""), made)
    O.ok("trash the page made from it", "trash_file", board_id=b1, file_id=made.get("id"))
    O.ok("trash the template", "trash_file", board_id=b1, file_id=template.get("id"))
    wiki = add_page(O, "create a wiki page", b1, spaces["wiki"], "Onboarding", "See [[Launch plan]].")
    found = O.ok("search finds the page", "search", board_id=b1, query="november")
    check("search result points at the page", any(p["id"] == page.get("id") for p in found.get("pages", [])), found)

    # Work items
    item = O.ok("create a work item", "create_work_item", board_id=b1, title="Book venue", priority="high", assignee="e2e_collab", due_on="2026-11-30")
    check("work item assigned and numbered", item.get("assignee") == "e2e_collab" and item.get("number", 0) >= 1, item)
    O.refused("assignee must be on the board", "create_work_item", "nobody called", board_id=b1, title="x", assignee="e2e_outsider")
    O.refused("bad date refused", "create_work_item", "due_on", board_id=b1, title="x", due_on="next week")
    moved = O.ok("move a work item to done", "update_work_item", board_id=b1, number=item.get("number"), state="done")
    check("state changed", moved.get("state") == "done")
    open_items = O.ok("list open work items", "list_work_items", board_id=b1)
    check("done item hidden by default", all(i["number"] != item.get("number") for i in open_items.get("work_items", [])))
    closed = O.ok("list including closed", "list_work_items", board_id=b1, include_closed=True)
    check("done item shown when asked", any(i["number"] == item.get("number") for i in closed.get("work_items", [])))
    O.ok("get a work item", "get_work_item", board_id=b1, number=item.get("number"))

    # Study: decks (.sdek) and quizzes (.squiz) are files of JSON, made and changed with the file tools.
    cards = [{"front": "Evaporation?", "back": "Water to vapour"}, {"front": "Condensation?", "back": "Vapour to droplets"}]
    deck = O.ok("create a deck with cards", "create_file", board_id=b1, space_id=spaces["study"], kind="sdek",
                content=json.dumps({"title": "Water cycle", "cards": cards}))
    deck_id = deck.get("id")
    deck_v1 = content(deck)
    check("deck has two cards, each given an id", len(deck_v1.get("cards", [])) == 2
          and all(len(c.get("id", "")) == 8 for c in deck_v1["cards"]), deck)
    O.refused("unknown kind of file refused", "create_file", "no kind of file", board_id=b1, space_id=spaces["study"], kind="xlsx", content="{}")
    O.refused("a deck outside a study space refused", "create_file", "this needs", board_id=b1, space_id=spaces["pages"], kind="sdek",
              content=json.dumps({"title": "x"}))
    O.refused("a file that isn't JSON refused", "create_file", "isn't JSON", board_id=b1, space_id=spaces["study"], kind="sdek", content="cards: lots")
    grown = dict(deck_v1, cards=deck_v1.get("cards", []) + [{"front": "Precipitation?", "back": "Rain, snow, hail"}])
    O.ok("add a card by writing the file", "write_file", board_id=b1, file_id=deck_id, version=deck.get("version"), content=json.dumps(grown))
    cards = content(O.ok("read the deck", "read_file", board_id=b1, file_id=deck_id)).get("cards", [])
    check("deck has three cards, the first two keeping their ids", len(cards) == 3
          and [c.get("id") for c in cards[:2]] == [c.get("id") for c in deck_v1.get("cards", [])], cards)
    card_id = cards[-1].get("id") if cards else None
    O.ok("change a card", "edit_file", board_id=b1, file_id=deck_id, old_string='"front": "Precipitation?"', new_string='"front": "Precipitation is?"')
    O.refused("edit of text that isn't there refused", "edit_file", "isn't in the file", board_id=b1, file_id=deck_id,
              old_string="Photosynthesis", new_string="x")
    O.refused("empty card refused", "edit_file", "", board_id=b1, file_id=deck_id, old_string='"back": "Rain, snow, hail"', new_string='"back": ""')
    quiz_text = json.dumps({"title": "Water cycle check", "questions": [
        {"prompt": "Rain, snow and hail are?", "choices": ["Precipitation", "Evaporation", "Condensation"], "answer": 0},
        {"prompt": "Water turning to vapour is called?", "choices": ["Evaporation"]},
    ]})
    O.refused("a quiz needs its deck", "create_file", "goes in a deck", board_id=b1, space_id=spaces["study"], kind="squiz", content=quiz_text)
    quiz = O.ok("write a quiz on the deck", "create_file", board_id=b1, space_id=spaces["study"], kind="squiz", parent_id=deck_id, content=quiz_text)
    quiz_id = quiz.get("id")
    check("quiz saved with its questions", len(content(quiz).get("questions", [])) == 2, quiz)
    files = O.ok("list files", "list_files", board_id=b1, space_id=spaces["study"]).get("files", [])
    paths = {f.get("id"): f.get("path", "") for f in files}
    check("files listed by path", paths.get(deck_id, "").endswith("/Water cycle.sdek") and paths.get(quiz_id, "").endswith("/Water cycle check.squiz"), files)

    # Diagrams (.sdiag) and presentations (.sslides) are files too.
    shapes = [
        {"id": "user", "kind": "ellipse", "x": 0, "y": 40, "text": "User"},
        {"id": "web", "kind": "rounded", "x": 220, "y": 40, "text": "Web app"},
        {"id": "api", "kind": "rect", "x": 440, "y": 40, "text": "API"},
        {"id": "db", "kind": "cylinder", "x": 660, "y": 30, "text": "Postgres"},
        {"id": "cache", "kind": "cylinder", "x": 440, "y": 220, "text": "Redis"},
    ]
    edges = [
        {"from": "user", "to": "web", "label": "HTTPS"},
        {"from": "web", "to": "api", "label": "JSON"},
        {"from": "api", "to": "db", "label": "SQL"},
    ]
    drawing = {"title": "Architecture", "shapes": shapes, "edges": edges}
    diagram = O.ok("draw a diagram", "create_file", board_id=b1, space_id=spaces["diagram"], kind="sdiag", content=json.dumps(drawing))
    diagram_id = diagram.get("id")
    drawn = content(diagram)
    check("diagram saved with shapes and arrows", len(drawn.get("shapes", [])) == 5 and len(drawn.get("edges", [])) == 3, diagram)
    shape_ids = {s.get("id") for s in drawn.get("shapes", [])}
    check("shapes named by the assistant read back with uuids", all(len(i or "") == 36 for i in shape_ids), drawn)
    O.refused("arrow to a missing shape refused", "create_file", "no shape", board_id=b1, space_id=spaces["diagram"], kind="sdiag",
              content=json.dumps({"title": "Bad", "shapes": shapes[:1], "edges": [{"from": "user", "to": "nowhere"}]}))
    O.refused("a diagram outside a diagram space refused", "create_file", "this needs", board_id=b1, space_id=spaces["slides"], kind="sdiag",
              content=json.dumps({"title": "x"}))
    O.ok("relabel a shape", "edit_file", board_id=b1, file_id=diagram_id, old_string='"text": "Redis"', new_string='"text": "Valkey"')
    # Written again by the shapes' names, from the first version: an arrow added, the relabel kept.
    grown = dict(drawing, edges=edges + [{"from": "api", "to": "cache", "label": "cache", "dashed": True}])
    O.ok("add an arrow by names, from the first version", "write_file", board_id=b1, file_id=diagram_id, version=diagram.get("version"),
         content=json.dumps(grown))
    redrawn = content(O.ok("read the diagram", "read_file", board_id=b1, file_id=diagram_id))
    check("names find the same shapes, and the change since stays", {s.get("id") for s in redrawn.get("shapes", [])} == shape_ids
          and len(redrawn.get("edges", [])) == 4 and any(s.get("text") == "Valkey" for s in redrawn.get("shapes", [])), redrawn)
    check("arrows read back pointing at the shapes' ids", all(e.get("from") in shape_ids and e.get("to") in shape_ids
                                                              for e in redrawn.get("edges", [])), redrawn.get("edges"))

    slides = [
        {"layout": "title", "title": "Launch", "body": "November"},
        {"title": "Plan", "body": "- Beta\n- Launch", "notes": "Keep it short"},
    ]
    talk = O.ok("make a presentation", "create_file", board_id=b1, space_id=spaces["slides"], kind="sslides",
                content=json.dumps({"title": "Launch talk", "theme": "ocean", "slides": slides}))
    talk_id = talk.get("id")
    told = content(talk)
    check("presentation saved with its slides and theme", len(told.get("slides", [])) == 2 and told.get("theme") == "ocean", talk)
    check("a slide without a layout is content", (told.get("slides") or [{}, {}])[1].get("layout") == "content", told.get("slides"))
    O.refused("unknown layout refused", "create_file", "spiral", board_id=b1, space_id=spaces["slides"], kind="sslides",
              content=json.dumps({"title": "Bad", "slides": [{"layout": "spiral"}]}))
    back = dict(told, slides=told.get("slides", []) + [{"layout": "section", "title": "Questions"}])
    O.ok("add a slide by writing the file", "write_file", board_id=b1, file_id=talk_id, version=talk.get("version"), content=json.dumps(back))
    rewritten = content(O.ok("read the presentation", "read_file", board_id=b1, file_id=talk_id))
    check("slide ids survive a round trip", [s.get("id") for s in rewritten.get("slides", [])][:2] == [s.get("id") for s in told.get("slides", [])]
          and len(rewritten.get("slides", [])) == 3, rewritten)
    O.ok("rename it by its title", "edit_file", board_id=b1, file_id=talk_id, old_string='"title": "Launch talk"', new_string='"title": "Launch day"')
    O.ok("change the theme, from the first version", "write_file", board_id=b1, file_id=talk_id, version=talk.get("version"),
         content=json.dumps(dict(told, theme="night")))
    merged_talk = content(O.ok("read the presentation again", "read_file", board_id=b1, file_id=talk_id))
    check("a write from an older version keeps the slide and title since", merged_talk.get("theme") == "night"
          and merged_talk.get("title") == "Launch day" and len(merged_talk.get("slides", [])) == 3, merged_talk)
    files = O.ok("list diagram and presentation files", "list_files", board_id=b1).get("files", [])
    paths = {f.get("id"): f.get("path", "") for f in files}
    check("diagrams and presentations listed by path", paths.get(diagram_id, "").endswith("/Architecture.sdiag")
          and paths.get(talk_id, "").endswith("/Launch day.sslides"), files)

    # LaTeX documents (.stex): one file holding its text files, each also read and written alone by its path.
    paper = O.ok("write a LaTeX document", "create_file", board_id=b1, space_id=spaces["latex"], kind="stex", content=json.dumps({
        "title": "Paper", "main": "main.tex",
        "files": [{"path": "main.tex", "body": "\\documentclass{article}\n\\begin{document}\nHello\n\\end{document}\n"}]}))
    paper_id = paper.get("id")
    check("the document reads back with its file", [f.get("path") for f in content(paper).get("files", [])] == ["main.tex"], paper)
    tex = O.ok("read one file by its path", "read_file", board_id=b1, file_id=paper_id, path="main.tex")
    check("a text file reads as it is, backslashes and all", tex.get("text", "").startswith("\\documentclass{article}"), tex)
    O.ok("write a new file by its path", "write_file", board_id=b1, file_id=paper_id, path="chapters/intro.tex", content="\\section{Intro}\n")
    O.ok("edit a file by its path", "edit_file", board_id=b1, file_id=paper_id, path="main.tex", old_string="Hello",
         new_string="\\input{chapters/intro}")
    O.refused("a path is for LaTeX documents only", "read_file", "path is for", board_id=b1, file_id=page.get("id"), path="main.tex")
    O.ok("upload a figure by its path", "write_file", board_id=b1, file_id=paper_id, path="figures/plot.png",
         data="iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==")
    fig = O.ok("read the figure", "read_file", board_id=b1, file_id=paper_id, path="figures/plot.png")
    check("an upload reads as its size and an address", fig.get("binary") is True and "/latex/" in fig.get("url", ""), fig)
    whole = O.ok("read the whole document", "read_file", board_id=b1, file_id=paper_id)
    project = content(whole)
    check("the whole document has both text files, the edit, and lists the upload",
          sorted(f.get("path") for f in project.get("files", [])) == ["chapters/intro.tex", "main.tex"]
          and any("\\input{chapters/intro}" in f.get("body", "") for f in project.get("files", []))
          and [u.get("path") for u in whole.get("uploads", [])] == ["figures/plot.png"], whole)
    clash = dict(project, files=project.get("files", []) + [{"path": "figures", "body": "x"}])
    O.refused("a text file where an upload is refused", "write_file", "uploaded", board_id=b1, file_id=paper_id,
              version=whole.get("version"), content=json.dumps(clash))
    renamed = dict(project, files=[dict(f, path="chapters/one.tex") if f.get("path") == "chapters/intro.tex" else f
                                   for f in project.get("files", [])])
    O.ok("rename a text file by writing the document", "write_file", board_id=b1, file_id=paper_id, version=whole.get("version"),
         content=json.dumps(renamed))
    O.ok("rename the figure by its path", "move_file", board_id=b1, file_id=paper_id, path="figures/plot.png", to="figures/chart.png")
    C.ok("collaborator deletes the figure", "trash_file", board_id=b1, file_id=paper_id, path="figures/chart.png")
    after = O.ok("read the document after", "read_file", board_id=b1, file_id=paper_id)
    check("renamed and deleted", sorted(f.get("path") for f in content(after).get("files", [])) == ["chapters/one.tex", "main.tex"]
          and after.get("uploads") == [], after)
    check("a LaTeX document is listed by path", any(f.get("id") == paper_id and f.get("path", "").endswith("/Paper.stex")
                                                    for f in O.ok("list LaTeX files", "list_files", board_id=b1, space_id=spaces["latex"]).get("files", [])))
    O.ok("list the space's references", "list_references", board_id=b1, space_id=spaces["latex"])

    # Apps
    O.ok("write an app", "set_app", board_id=b1, space_id=spaces["app"], source="<!doctype html><title>Votes</title><p>Hello</p>")
    app = O.ok("read the app", "get_app", board_id=b1, space_id=spaces["app"])
    check("app source comes back", "Hello" in app.get("source", ""))
    O.ok("read the app's data", "get_app_data", board_id=b1, space_id=spaces["app"])
    O.ok("list meetings", "list_meetings", board_id=b1)

    # --- What people do besides writing: copies, moves, history, the trash ---
    copy = O.ok("duplicate a page", "duplicate_file", board_id=b1, file_id=page.get("id"))
    check("the copy is a new page", copy.get("id") not in (None, page.get("id")), copy)
    files = O.ok("list the copy", "list_files", board_id=b1, space_id=spaces["pages"]).get("files", [])
    check("the copy took the page under it along", any(f.get("parent_id") == copy.get("id") and f.get("path", "").endswith("/Budget.smd")
                                                       for f in files), files)
    O.ok("move the copy under the page", "move_file", board_id=b1, file_id=copy.get("id"), parent_id=page.get("id"), before_id=child.get("id"))
    files = O.ok("list after the move", "list_files", board_id=b1, space_id=spaces["pages"]).get("files", [])
    under = [f.get("id") for f in files if f.get("parent_id") == page.get("id")]
    check("the copy is under the page, before its first child", under == [copy.get("id"), child.get("id")], files)
    O.refused("a page can't go inside itself", "move_file", "", board_id=b1, file_id=page.get("id"), parent_id=copy.get("id"))
    O.refused("a diagram doesn't go in anything", "move_file", "doesn't go in", board_id=b1, file_id=diagram_id, parent_id=talk_id)
    append(C, "collaborator adds to the page", b1, page.get("id"), "Collaborator note.")
    history = O.ok("page history", "file_history", board_id=b1, file_id=page.get("id"))
    versions = history.get("versions", [])
    check("history has each person's editing", len(versions) >= 2 and versions[0].get("edited_by") == "e2e_collab", history)
    first = versions[-1].get("version_id") if versions else None
    old = O.ok("read an old version", "read_file_version", board_id=b1, file_id=page.get("id"), version_id=first)
    check("an old version reads as the file did", "Launch plan" in old.get("content", "") and old.get("changes"), old)
    O.ok("put back the owner's version", "restore_file_version", board_id=b1, file_id=page.get("id"), version_id=first)
    again = O.ok("read the restored page", "read_file", board_id=b1, file_id=page.get("id"))
    check("restored page is without the later note", "Collaborator note" not in page_body(again) and "November" in page_body(again), again)
    check("the restore is a version of its own", len(O.ok("history after", "file_history", board_id=b1, file_id=page.get("id")).get("versions", []))
          == len(versions) + 1)
    paper_history = O.ok("a LaTeX document's history", "file_history", board_id=b1, file_id=paper_id).get("versions", [])
    check("LaTeX documents keep versions too", len(paper_history) >= 1, paper_history)

    O.ok("rename a diagram", "edit_file", board_id=b1, file_id=diagram_id, old_string='"title": "Architecture"', new_string='"title": "System map"')
    dcopy = O.ok("duplicate a diagram", "duplicate_file", board_id=b1, file_id=diagram_id)
    pcopy = O.ok("duplicate a presentation", "duplicate_file", board_id=b1, file_id=talk_id)
    files = O.ok("list files with the copies", "list_files", board_id=b1).get("files", [])
    in_diagrams = [f for f in files if f.get("space_id") == spaces["diagram"]]
    check("the copy is last, as \"Copy of …\"", bool(in_diagrams) and in_diagrams[-1].get("id") == dcopy.get("id")
          and in_diagrams[-1].get("path", "").endswith("/Copy of System map.sdiag"), files)
    check("the presentation's copy too", any(f.get("id") == pcopy.get("id") and f.get("path", "").endswith("/Copy of Launch day.sslides")
                                            for f in files), files)
    copied = content(O.ok("read the diagram's copy", "read_file", board_id=b1, file_id=dcopy.get("id")))
    check("the copy has the drawing", len(copied.get("shapes", [])) == 5 and len(copied.get("edges", [])) == 4, copied)
    C.refused("collaborator can't trash a diagram", "trash_file", "", board_id=b1, file_id=dcopy.get("id"))
    O.ok("trash the diagram copy", "trash_file", board_id=b1, file_id=dcopy.get("id"))
    O.ok("trash the presentation copy", "trash_file", board_id=b1, file_id=pcopy.get("id"))
    O.refused("can't change a trashed diagram", "edit_file", "trash", board_id=b1, file_id=dcopy.get("id"),
              old_string='"title": "Copy of System map"', new_string='"title": "x"')
    # Written from the version first read: the cards added and changed since stay.
    O.ok("describe a deck, from an older version", "write_file", board_id=b1, file_id=deck_id, version=deck.get("version"),
         content=json.dumps(dict(deck_v1, description="Year 7 science")))
    merged = content(O.ok("read the deck again", "read_file", board_id=b1, file_id=deck_id))
    check("a write from an older version keeps what changed since", merged.get("description") == "Year 7 science"
          and len(merged.get("cards", [])) == 3 and any(c.get("front") == "Precipitation is?" for c in merged.get("cards", [])), merged)
    C.refused("collaborator can't trash a deck", "trash_file", "", board_id=b1, file_id=deck_id)
    O.ok("trash a deck", "trash_file", board_id=b1, file_id=deck_id)
    check("a trashed deck still reads, as in the trash", O.ok("read a trashed deck", "read_file", board_id=b1, file_id=deck_id).get("in_trash") is True)
    O.refused("can't change a trashed deck", "edit_file", "trash", board_id=b1, file_id=deck_id, old_string='"Water cycle"', new_string='"Rain cycle"')
    files = O.ok("list files with the deck in the trash", "list_files", board_id=b1, space_id=spaces["study"]).get("files", [])
    check("the deck and its quiz are out of the list", not ({deck_id, quiz_id} & {f.get("id") for f in files}), files)
    O.ok("trash a page", "trash_file", board_id=b1, file_id=copy.get("id"))
    C.refused("collaborator can't restore from the trash", "restore_file", "", board_id=b1, file_id=copy.get("id"))
    C.refused("collaborator can't trash a LaTeX document", "trash_file", "", board_id=b1, file_id=paper_id)
    O.ok("trash a LaTeX document", "trash_file", board_id=b1, file_id=paper_id)
    trash = O.ok("list the trash", "list_trash", board_id=b1).get("trash", [])
    kinds = {t.get("kind") for t in trash}
    check("trash lists every kind trashed", {"page", "deck", "diagram", "presentation", "latex"} <= kinds, kinds)
    check("each says how to restore it", all(t.get("restore_with", "").startswith("restore_") for t in trash), trash)
    check("files come back with restore_file", all(t.get("restore_with") == "restore_file" for t in trash
                                                   if t.get("kind") in ("page", "deck", "quiz", "diagram", "presentation", "latex")), trash)
    O.ok("restore the page", "restore_file", board_id=b1, file_id=copy.get("id"))
    O.ok("restore the LaTeX document", "restore_file", board_id=b1, file_id=paper_id)
    O.ok("restore the deck", "restore_file", board_id=b1, file_id=deck_id)
    files = O.ok("list files with the deck back", "list_files", board_id=b1, space_id=spaces["study"]).get("files", [])
    check("the deck brings its quiz back", {deck_id, quiz_id} <= {f.get("id") for f in files}, files)
    O.ok("trash a quiz", "trash_file", board_id=b1, file_id=quiz_id)
    trash = O.ok("list the trash again", "list_trash", board_id=b1).get("trash", [])
    check("the trash lists the quiz", any(t.get("kind") == "quiz" and t.get("id") == quiz_id for t in trash), trash)
    O.ok("restore the quiz", "restore_file", board_id=b1, file_id=quiz_id)
    O.ok("restore the diagram", "restore_file", board_id=b1, file_id=dcopy.get("id"))
    O.ok("restore the presentation", "restore_file", board_id=b1, file_id=pcopy.get("id"))

    second = O.ok("another work item", "create_work_item", board_id=b1, title="Print flyers")
    O.ok("move a work item into doing, first", "move_work_item", board_id=b1, number=second.get("number"), state="in_progress")
    O.refused("unknown column refused", "move_work_item", "state", board_id=b1, number=second.get("number"), state="someday")
    renamed = O.ok("rename a space", "update_space", board_id=b1, space_id=spaces["pages"], title="Plans", emoji="📋")
    check("space renamed", renamed.get("title") == "Plans", renamed)
    O.ok("move a space first", "move_space", board_id=b1, space_id=spaces["pages"], before=spaces["todo"])
    extra = O.ok("a space to trash", "create_space", board_id=b1, kind="pages", title="Scratch")
    C.refused("collaborator can't trash a space", "trash_space", "", board_id=b1, space_id=extra.get("id"))
    O.ok("trash a space", "trash_space", board_id=b1, space_id=extra.get("id"))
    O.ok("restore a space", "restore_space", board_id=b1, space_id=extra.get("id"))
    O.ok("app data: set", "set_app_data", board_id=b1, space_id=spaces["app"], key="vote:1", value={"yes": 3})
    data = O.ok("app data: read", "get_app_data", board_id=b1, space_id=spaces["app"])
    check("app data kept", "vote:1" in json.dumps(data), data)
    O.ok("app data: delete", "delete_app_data", board_id=b1, space_id=spaces["app"], key="vote:1")

    # Meetings
    meeting = O.ok("schedule a weekly meeting", "create_meeting", board_id=b1, title="Stand-up", starts_at="2030-01-07T09:00:00Z",
                   time_zone="Europe/London", repeat="weekly")
    mid = meeting.get("meeting_id")
    O.refused("a time zone that isn't one refused", "create_meeting", "", board_id=b1, title="x", starts_at="2030-01-07T09:00:00Z",
              time_zone="Mars/Olympus")
    O.ok("change its title", "update_meeting", board_id=b1, meeting_id=mid, title="Daily stand-up")
    times = [m["starts_at"] for m in O.ok("list meetings again", "list_meetings", board_id=b1).get("meetings", []) if m.get("meeting_id") == mid]
    check("the series shows its times", len(times) >= 2, times)
    if len(times) >= 2:
        C.ok("collaborator says they're going", "answer_meeting", board_id=b1, meeting_id=mid, starts_at=times[0], answer="going")
        O.ok("skip one time", "skip_meeting", board_id=b1, meeting_id=mid, starts_at=times[1])
        O.ok("stop the series after the first", "stop_meeting", board_id=b1, meeting_id=mid, last_starts_at=times[0])
    C.refused("collaborator can't cancel someone else's meeting", "cancel_meeting", "", board_id=b1, meeting_id=mid)
    O.ok("cancel it", "cancel_meeting", board_id=b1, meeting_id=mid)

    # Pictures: a 2x2 PNG, for a page, then shown in it.
    png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg=="
    pic = O.ok("upload a picture for a page", "upload_image", board_id=b1, page_id=page.get("id"), data=png, alt="Red square")
    check("picture comes back as Markdown", pic.get("markdown", "").startswith("![Red square](/api/card-images/"), pic)
    append(O, "put it in the page", b1, page.get("id"), pic.get("markdown", ""))
    O.ok("data: URLs work too", "upload_image", board_id=b1, work_item=second.get("number"), data="data:image/png;base64," + png)
    O.refused("not a picture refused", "upload_image", "picture", board_id=b1, page_id=page.get("id"), data="aGVsbG8=")
    O.refused("needs exactly one target", "upload_image", "exactly one", board_id=b1, data=png)
    V.refused("viewer can't upload", "upload_image", "", board_id=b1, page_id=page.get("id"), data=png)
    O_read.refused("read-only token can't upload", "upload_image", "read only", board_id=b1, page_id=page.get("id"), data=png)

    # --- Trash -------------------------------------------------------------
    O.ok("owner trashes a work item", "trash_work_item", board_id=b1, number=item.get("number"))
    O.refused("can't change a trashed work item", "update_work_item", "trash", board_id=b1, number=item.get("number"), title="y")
    sql(f"UPDATE spaces SET trashed_at = now() WHERE id = '{spaces['wiki']}';")
    O.refused("can't add to a trashed space", "create_file", "trash", board_id=b1, space_id=spaces["wiki"], kind="smd", content=page_text("x"))
    ok, _ = O.call("edit_file", board_id=b1, file_id=wiki.get("id"), old_string="See", new_string="Read")
    check("can't edit a page in a trashed space", not ok)
    sql(f"UPDATE spaces SET trashed_at = NULL WHERE id = '{spaces['wiki']}';")

    # --- Collaborator: edits, but no deleting --------------------------------
    append(C, "collaborator edits a page", b1, page.get("id"), "Rewritten.")
    C.ok("collaborator adds a space", "create_space", board_id=b1, kind="pages", title="Collab notes")
    C.refused("collaborator can't trash a page", "trash_file", "", board_id=b1, file_id=child.get("id"))
    C.ok("collaborator changes a card", "edit_file", board_id=b1, file_id=deck_id, old_string='"back": "Rain, snow, hail"',
         new_string='"back": "Rain, snow or hail"')
    # A card goes by writing its deck without it.
    now = O.ok("read the deck to drop a card", "read_file", board_id=b1, file_id=deck_id)
    kept = content(now)
    kept["cards"] = [c for c in kept.get("cards", []) if c.get("id") != card_id]
    O.ok("owner drops that card", "write_file", board_id=b1, file_id=deck_id, version=now.get("version"), content=json.dumps(kept))
    left = content(O.ok("read the deck without it", "read_file", board_id=b1, file_id=deck_id)).get("cards", [])
    check("the card is gone and the others stay", len(left) == 2 and all(c.get("id") != card_id for c in left), left)
    O.ok("owner can trash that page", "trash_file", board_id=b1, file_id=child.get("id"))

    # The board takes mcp.write away from collaborators.
    sql(f"""INSERT INTO board_role_permissions (board_id, role, permissions)
            VALUES ('{b1}', 'collaborator', ARRAY['content.edit', 'spaces.manage', 'meetings.schedule', 'mcp.read']);""")
    C.refused("collaborator without mcp.write can't write", "edit_file", "can read through MCP but not make changes",
              board_id=b1, file_id=page.get("id"), old_string="Launch", new_string="nope")
    C.ok("but can still read", "read_file", board_id=b1, file_id=page.get("id"))
    ok, data = C.call("list_boards")
    b = {x["id"]: x for x in data["boards"]}.get(b1, {}) if ok else {}
    check("list_boards says the collaborator can't write", b.get("can_read") is True and b.get("can_write") is False, b)
    sql(f"UPDATE board_role_permissions SET permissions = ARRAY['content.edit'] WHERE board_id = '{b1}' AND role = 'collaborator';")
    C.refused("collaborator without mcp.read can't read", "read_file", "doesn't include MCP access", board_id=b1, file_id=page.get("id"))
    sql(f"DELETE FROM board_role_permissions WHERE board_id = '{b1}';")
    C.ok("collaborator back to the defaults", "read_file", board_id=b1, file_id=page.get("id"))

    # --- Private spaces -----------------------------------------------------
    mine = C.ok("collaborator adds a private pages space", "create_space", board_id=b1, kind="pages", title="My notes", private=True)
    check("private space says so", mine.get("private") is True, mine)
    secret = add_page(C, "collaborator writes in it", b1, mine.get("id"), "Secret plan", "zebra-umbrella")
    add_page(C, "collaborator can trash in their own private space (no Delete in role)", b1, mine.get("id"), "Scrap")
    scrap = [f for f in C.ok("list own private pages", "list_files", board_id=b1, space_id=mine.get("id")).get("files", [])
             if f.get("path", "").endswith("/Scrap.smd")]
    C.ok("trash a page in own private space", "trash_file", board_id=b1, file_id=scrap[0]["id"] if scrap else None)
    C.refused("but still can't trash in a shared space", "trash_file", "", board_id=b1, file_id=page.get("id"))
    got = O.ok("owner reads the board", "get_board", board_id=b1)
    check("owner's get_board hides the private space", all(sp["id"] != mine.get("id") for sp in got.get("spaces", [])))
    got = C.ok("collaborator reads the board", "get_board", board_id=b1)
    check("collaborator's get_board shows it", any(sp["id"] == mine.get("id") and sp.get("private") for sp in got.get("spaces", [])))
    O.refused("owner can't read a page in it", "read_file", "not found", board_id=b1, file_id=secret.get("id"))
    O.refused("owner can't edit a page in it", "edit_file", "not found", board_id=b1, file_id=secret.get("id"), old_string="zebra", new_string="x")
    O.refused("owner can't see its history", "file_history", "not found", board_id=b1, file_id=secret.get("id"))
    O.refused("owner can't trash a page in it", "trash_file", "", board_id=b1, file_id=secret.get("id"))
    O.refused("owner can't add to it", "create_file", "no such space", board_id=b1, space_id=mine.get("id"), kind="smd", content=page_text("x"))
    O.refused("owner can't list its files (as for a space that doesn't exist)", "list_files", "no such space", board_id=b1, space_id=mine.get("id"))
    listed = O.ok("owner lists all files", "list_files", board_id=b1)
    check("owner's file list leaves out private pages", all(f["id"] != secret.get("id") for f in listed.get("files", [])))
    found = O.ok("owner searches", "search", board_id=b1, query="zebra-umbrella")
    check("search doesn't find private pages for others", not found.get("pages"), found)
    found = C.ok("collaborator searches", "search", board_id=b1, query="zebra-umbrella")
    check("search finds them for their owner", len(found.get("pages", [])) == 1, found)
    # Other kinds, owned by the owner and hidden from the collaborator.
    pd = O.ok("owner adds a private diagram space", "create_space", board_id=b1, kind="diagram", title="Draft", private=True)
    pdiag = O.ok("owner draws in it", "create_file", board_id=b1, space_id=pd.get("id"), kind="sdiag",
                 content=json.dumps({"title": "Secret map", "shapes": shapes[:2]}))
    C.refused("collaborator can't read that diagram", "read_file", "", board_id=b1, file_id=pdiag.get("id"))
    C.refused("collaborator can't redraw it", "write_file", "", board_id=b1, file_id=pdiag.get("id"), version=pdiag.get("version") or "",
              content=json.dumps({"title": "Mine now"}))
    C.refused("collaborator can't copy it", "duplicate_file", "", board_id=b1, file_id=pdiag.get("id"))
    dl = C.ok("collaborator lists files", "list_files", board_id=b1)
    check("file list leaves the diagram out", all(f.get("id") != pdiag.get("id") for f in dl.get("files", [])), dl)
    pt = O.ok("owner adds a private todo board", "create_space", board_id=b1, kind="todo", title="Mine", private=True)
    pitem = O.ok("owner adds an item to it", "create_work_item", board_id=b1, space_id=pt.get("id"), title="Private chore")
    C.refused("collaborator can't get that item", "get_work_item", "", board_id=b1, number=pitem.get("number"))
    C.refused("collaborator can't change that item", "update_work_item", "", board_id=b1, number=pitem.get("number"), title="x")
    wl = C.ok("collaborator lists work items", "list_work_items", board_id=b1, include_closed=True)
    check("work item list leaves it out", all(i["number"] != pitem.get("number") for i in wl.get("work_items", [])))
    ps = O.ok("owner adds a private study space", "create_space", board_id=b1, kind="study", title="Mine", private=True)
    pdeck = O.ok("owner makes a deck there", "create_file", board_id=b1, space_id=ps.get("id"), kind="sdek",
                 content=json.dumps({"title": "Secret deck", "cards": [{"front": "a", "back": "b"}]}))
    C.refused("collaborator can't open that deck", "read_file", "", board_id=b1, file_id=pdeck.get("id"))
    C.refused("collaborator can't write it", "write_file", "", board_id=b1, file_id=pdeck.get("id"), version=pdeck.get("version") or "",
              content=json.dumps({"title": "Mine now"}))
    C.refused("collaborator can't edit its cards", "edit_file", "", board_id=b1, file_id=pdeck.get("id"), old_string='"front": "a"', new_string='"front": "x"')
    C.refused("collaborator can't add a quiz to it", "create_file", "", board_id=b1, space_id=ps.get("id"), kind="squiz",
              parent_id=pdeck.get("id"), content=quiz_text)
    C.refused("collaborator can't trash it", "trash_file", "", board_id=b1, file_id=pdeck.get("id"))
    fl = C.ok("collaborator lists files", "list_files", board_id=b1)
    check("file list leaves it out", all(f.get("id") != pdeck.get("id") for f in fl.get("files", [])), fl)
    pa = O.ok("owner adds a private app space", "create_space", board_id=b1, kind="app", title="Mine", private=True)
    C.refused("collaborator can't read that app", "get_app", "", board_id=b1, space_id=pa.get("id"))
    C.refused("collaborator can't write that app", "set_app", "", board_id=b1, space_id=pa.get("id"), source="<p>x</p>")
    # A role that may use MCP but not edit shared content can still add and fill its own private space.
    mcp_role = str(uuid.uuid4())
    sql(f"INSERT INTO board_custom_roles (id, board_id, name, permissions) VALUES ('{mcp_role}', '{b1}', 'MCP only', ARRAY['mcp.read', 'mcp.write']);")
    sql(f"UPDATE board_members SET custom_role_id = '{mcp_role}' WHERE board_id = '{b1}' AND user_id = '{reader}';")
    R.refused("MCP-only role can't add a shared space", "create_space", "", board_id=b1, kind="pages")
    own = R.ok("MCP-only role adds a private space", "create_space", board_id=b1, kind="pages", private=True)
    add_page(R, "and writes in it", b1, own.get("id"), "Mine")
    R.refused("but not in shared spaces", "create_file", "", board_id=b1, space_id=spaces["pages"], kind="smd", content=page_text("x"))
    V.refused("viewer without MCP can't add a private space either", "create_space", "doesn't include MCP access", board_id=b1, kind="pages", private=True)
    O_read.refused("read-only token can't add a private space", "create_space", "read only", board_id=b1, kind="pages", private=True)
    sql(f"UPDATE board_members SET custom_role_id = '{role_id}' WHERE board_id = '{b1}' AND user_id = '{reader}';")

    # --- Why writing is refused -----------------------------------------------
    ok, data = O_read.call("list_boards")
    check("read-only token: connection says read only", ok and data.get("connection") == "read only", data)
    b = {x["id"]: x for x in data.get("boards", [])}.get(b1, {})
    check("read-only token: reason names the connection", "read only" in str(b.get("cant_write_because")), b)
    ok, data = O.call("list_boards")
    b = {x["id"]: x for x in data.get("boards", [])}.get(b1, {})
    check("write token: no reason when it can write", data.get("connection") == "read and write" and b.get("cant_write_because") is None, b)
    ok, data = R.call("list_boards")
    b = {x["id"]: x for x in data.get("boards", [])}.get(b1, {})
    check("role without mcp.write: reason names the role", "role" in str(b.get("cant_write_because")), b)

    # --- Other roles and people --------------------------------------------
    V.refused("viewer has no MCP by default", "get_board", "doesn't include MCP access", board_id=b1)
    R.ok("custom role with mcp.read reads", "read_file", board_id=b1, file_id=diagram_id)
    R.refused("custom role without mcp.write can't write", "create_file", "not make changes", board_id=b1, space_id=spaces["pages"], kind="smd",
              content=page_text("x"))
    U.ok("unverified member reads", "list_files", board_id=b1)
    U.refused("unverified member can't write", "create_file", "verify your email", board_id=b1, space_id=spaces["pages"], kind="smd",
              content=page_text("x"))
    ok, data = U.call("list_boards")
    b = {x["id"]: x for x in data.get("boards", [])}.get(b1, {})
    check("unverified member: list_boards says can't write, and why", b.get("can_write") is False and "verify your email" in str(b.get("cant_write_because")), b)
    X.refused("outsider refused", "get_board", "aren't on it", board_id=b1)
    ok, data = X.call("list_boards")
    check("outsider's list_boards doesn't show the board", ok and all(x["id"] != b1 for x in data["boards"]))

    # --- Token limits -----------------------------------------------------------
    O_read.refused("read-only token can't write", "create_file", "read only", board_id=b1, space_id=spaces["pages"], kind="smd",
                   content=page_text("x"))
    O_read.ok("read-only token reads", "read_file", board_id=b1, file_id=page.get("id"))
    O_b2.refused("board-limited token refused elsewhere", "get_board", "isn't for that board", board_id=b1)
    ok, data = O_b2.call("list_boards")
    check("board-limited token lists only its board", ok and [x["id"] for x in data["boards"]] == [b2], data)
    O_b2.refused("ids from another board don't work", "read_file", "no such file", board_id=b2, file_id=page.get("id"))

    # --- MCP off again stops everything ----------------------------------------
    sql(f"UPDATE boards SET mcp_enabled = false WHERE id = '{b1}';")
    O.refused("owner refused once MCP is off", "read_file", "MCP is off", board_id=b1, file_id=page.get("id"))
    C.refused("collaborator refused once MCP is off", "edit_file", "MCP is off", board_id=b1, file_id=page.get("id"), old_string="Launch", new_string="x")
    sql(f"UPDATE boards SET mcp_enabled = true WHERE id = '{b1}';")

    # --- WebMCP: the website's session, with the same checks -------------------
    OB, VB, RB, UB = Browser(owner), Browser(viewer), Browser(reader), Browser(unverified)
    list_body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
    s, _, _ = fetch("POST", "/api/webmcp", list_body, OB.headers(Origin="https://evil.example"))
    check("WebMCP refuses other sites", s == 403)
    s, _, _ = fetch("POST", "/api/webmcp", list_body, {k: v for k, v in OB.headers().items() if k != "Origin"})
    check("WebMCP refuses requests that aren't from a page", s == 403)
    s, _, _ = fetch("POST", "/api/webmcp", list_body, OB.headers(**{"Content-Type": "text/plain"}))
    check("WebMCP refuses what isn't JSON (a form elsewhere)", s == 403)
    s, _, _ = fetch("POST", "/api/webmcp", list_body, {k: v for k, v in OB.headers().items() if k != "Cookie"})
    check("WebMCP needs someone signed in", s == 401)
    check("WebMCP lists every tool", OB.tool_names() == all_tools)
    OB.ok("WebMCP: owner reads", "read_file", board_id=b1, file_id=page.get("id"))
    VB.refused("WebMCP: viewer has no MCP by default", "get_board", "doesn't include MCP access", board_id=b1)
    RB.ok("WebMCP: mcp.read role reads", "list_files", board_id=b1)
    RB.refused("WebMCP: mcp.read role can't write", "create_file", "can read through MCP but not make changes", board_id=b1,
               space_id=spaces["pages"], kind="smd", content=page_text("x"))
    UB.refused("WebMCP: unverified member can't write", "create_file", "verify your email", board_id=b1, space_id=spaces["pages"],
               kind="smd", content=page_text("x"))
    sql(f"UPDATE boards SET mcp_enabled = false WHERE id = '{b1}';")
    OB.refused("WebMCP: refused once MCP is off on the board", "read_file", "MCP is off", board_id=b1, file_id=page.get("id"))
    sql(f"UPDATE boards SET mcp_enabled = true WHERE id = '{b1}';")

    # --- Revoked token ------------------------------------------------------
    sql(f"UPDATE api_tokens SET revoked_at = now() WHERE user_id = '{outsider}';")
    s, h, _ = fetch("POST", "/mcp", json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
                   {"Content-Type": "application/json", "Authorization": "Bearer " + X.token})
    check("revoked token gets 401", s == 401 and "invalid_token" in h.get("www-authenticate", ""))

    if KEEP:
        print(json.dumps({"token": O.token, "read_token": O_read.token, "board": b1, "spaces": spaces, "diagram": diagram_id}))
finally:
    if not KEEP:
        cleanup()

print(f"\n{'all good' if not FAILED else str(len(FAILED)) + ' failed: ' + ', '.join(FAILED)}")
sys.exit(1 if FAILED else 0)
