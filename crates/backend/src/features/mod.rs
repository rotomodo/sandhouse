//! The feature pages (`models::feature`): what SandHouse does, one page per
//! feature, written for people searching for a tool like it ("free
//! collaborative flash cards", "MCP server for Claude"). Each body is a
//! Markdown file beside this one, listed in `FEATURES`. Only the server has
//! them; the pages fetch them (`api::features`), as the blog's do.
//!
//! How to add or change one: `docs/guides/feature-pages.md`.

use models::feature::{Feature as FeaturePage, FeatureInfo, Question};

/// One feature.
struct Feature {
    /// Its address: `/features/<slug>`. Never change it once published.
    slug: &'static str,
    /// What it's called, in the index and the links between pages.
    name: &'static str,
    /// The phrase people search for, in about 60 characters.
    title: &'static str,
    /// What it does, in at most 155 characters (`DESCRIPTION_CHARS`).
    description: &'static str,
    /// The `<h1>`.
    heading: &'static str,
    /// The line under it.
    lead: &'static str,
    /// schema.org's `applicationCategory`, one Google lists.
    category: &'static str,
    /// Markdown, from its first `##` section.
    body: &'static str,
    /// Three or so, each answered in plain text.
    questions: &'static [(&'static str, &'static str)],
}

/// Every feature, in the index's order: finding people, the board, then
/// its kinds of space, then what spans them.
const FEATURES: &[Feature] = &[
    Feature {
        slug: "discover",
        name: "Discover and Find people",
        title: "Find collaborators for your project, free",
        description: "Find cofounders, study partners and collaborators for passion projects, startups, games and research on SandHouse. Free to use, no hiring fees.",
        heading: "Find people who want to build the same thing you do",
        lead: "There's no landing page to get past: visitors arrive straight in Discover, a live feed of projects looking for collaborators and people looking for a group.",
        category: "SocialNetworkingApplication",
        body: include_str!("discover.md"),
        questions: &[
            (
                "Is SandHouse free?",
                "Yes. Posting, finding people and working together on a board are all free. SandHouse is built for non-monetary projects, so there are no paid listings or hiring fees.",
            ),
            (
                "How do I find collaborators for my project?",
                "Post your project on Discover with a kind, a title and a description of who you're looking for, and link it to your board. You can also browse Find people, which lists the people whose answers are closest to yours first, and click Ask to team up.",
            ),
            (
                "Can I look only for students, or people near my time zone?",
                "Yes. Under Settings → Find people you can narrow the list to verified students, people at your school, or people in a nearby time zone. Students get a Verified student badge by confirming a school .edu email.",
            ),
        ],
    },
    Feature {
        slug: "boards",
        name: "Boards",
        title: "Free group workspace with chat, voice and meetings",
        description: "A shared home for your project group. Start a SandHouse board with no account: text channels, unrecorded voice calls, meetings and project spaces.",
        heading: "One shared home for your group's chat, calls and work",
        lead: "Start a board with just a name, no account required. You get text channels, drop-in voice rooms, scheduled meetings and project spaces in one place.",
        category: "CommunicationApplication",
        body: include_str!("boards.md"),
        questions: &[
            (
                "Do I need an account to start a board?",
                "No. Click Start a board, give it a name and you're in. Without an account the board is saved in your browser on that device, and it's private. Sign in on the same device and it moves to your account, so you can invite people and use voice.",
            ),
            (
                "Are voice calls recorded?",
                "No. Nothing in a voice channel is recorded. You can mute, deafen and share your screen, and stay in the call while you move around the site.",
            ),
            (
                "Can I get back something that was deleted?",
                "Things moved to the trash wait there until someone restores them or deletes them for good. If something was deleted for good, the board's owner can bring the board's spaces back to any point in the last 7 days under Settings → History.",
            ),
        ],
    },
    Feature {
        slug: "pages-and-wikis",
        name: "Pages and wikis",
        title: "Collaborative notes and public wikis, edited live",
        description: "Write notes, specs and public docs together in real time, free. Offline editing, spreadsheet-style tables, LaTeX math, Mermaid diagrams and PDF export.",
        heading: "Notes, specs and public wikis your group edits together",
        lead: "Write together in real time, even when your Wi-Fi drops. Turn messy chat decisions into nested pages, or publish a clean wiki for the whole web to read.",
        category: "BusinessApplication",
        body: include_str!("pages-and-wikis.md"),
        questions: &[
            (
                "Can several people edit the same page at once?",
                "Yes. Several people can type in the same page, even on the same line, without losing each other's work. Changes show up as they're typed, and every page keeps a history you can restore from.",
            ),
            (
                "Can I publish a wiki for anyone to read?",
                "Yes. Set a wiki space to Public and anyone with the link can read it, signed in or not, and search engines can find it. Only the board's members can edit it. Publishing needs the Publish spaces permission.",
            ),
            (
                "Do I need to know Markdown?",
                "No. What you type is formatted as you type it, and / opens a list of everything you can add: headings, lists, tables, equations, pictures, links and more.",
            ),
        ],
    },
    Feature {
        slug: "todo-boards",
        name: "Todo boards",
        title: "Free kanban and todo boards for groups",
        description: "Track tasks together with Kanban or List views, numbered work items, checklists, labels and sprint cycles. Free, and built for the keyboard.",
        heading: "Keep track of who's doing what, without project-management bloat",
        lead: "Every work item gets a number on the board, a Kanban or List view, checklists and optional cycles, all within reach of your keyboard.",
        category: "BusinessApplication",
        body: include_str!("todo-boards.md"),
        questions: &[
            (
                "Are todo boards free?",
                "Yes. Todo boards come with every SandHouse board, free, and a board can have as many as it needs.",
            ),
            (
                "Can I plan work in sprints?",
                "Yes. A cycle is a stretch of time, like a two-week sprint, with the work items planned for it. Each todo board has its own cycles, and showing one gives its dates, how many items are done and the days left.",
            ),
            (
                "Can I make a todo board public?",
                "No. Todo boards are only for the board's members, or the members you choose. Wikis, diagrams, slides and study spaces can be made public.",
            ),
        ],
    },
    Feature {
        slug: "flash-cards",
        name: "Flash cards and study",
        title: "Free collaborative flash cards for study groups",
        description: "Make and edit flash cards together, free. Your study group shares decks and quizzes, and each person keeps their own spaced-repetition progress.",
        heading: "Make flash cards together, learn at your own pace",
        lead: "Everyone on your board adds to and edits the same decks and notes, while SandHouse keeps each person's spaced-repetition schedule on its own.",
        category: "EducationalApplication",
        body: include_str!("flash-cards.md"),
        questions: &[
            (
                "Are SandHouse flash cards free?",
                "Yes. Study spaces are free, with as many decks and cards as you need, and everyone on the board can study, viewers included.",
            ),
            (
                "Can my study group edit the same flash cards?",
                "Yes. Everyone whose role can edit content (collaborators and up, by default) can add and change cards in a shared deck. Each person's progress through the deck is their own.",
            ),
            (
                "How does the spaced repetition work?",
                "Cards move up through five boxes as you get them right, coming back after 1, 3, 7, 16 and then 35 days. A card in the fifth box counts as learned, and getting one wrong sends it back to the first box.",
            ),
            (
                "Can I share a deck with people outside my group?",
                "Yes. Make the study space public and anyone with the link can read its notes and flip through each deck's cards. Studying, quizzes and progress stay with the board.",
            ),
        ],
    },
    Feature {
        slug: "diagrams",
        name: "Diagrams",
        title: "Free collaborative diagram and flowchart editor",
        description: "Draw flowcharts, architecture and database diagrams together in real time, free. Import Mermaid or draw.io, and export PNG, SVG or draw.io.",
        heading: "Boxes, arrows and architecture sketches, drawn together live",
        lead: "Map out user flows, database tables and system diagrams with live pointers, arrows that stay attached, and Mermaid and draw.io import and export.",
        category: "DesignApplication",
        body: include_str!("diagrams.md"),
        questions: &[
            (
                "Can several people edit a diagram at once?",
                "Yes. Everyone with the diagram open sees the others' pointers with their names, and changes are merged shape by shape as they're saved.",
            ),
            (
                "Can I import diagrams from draw.io or Mermaid?",
                "Yes. Import adds a Mermaid flowchart or a draw.io file to the diagram, and you can download any diagram as PNG, SVG or a draw.io file.",
            ),
            (
                "Do diagrams keep a version history?",
                "No. Pages do, but diagrams don't, so duplicate a diagram before big changes. Diagrams moved to the trash can be restored, and a board's owner can bring its spaces back to any point in the last 7 days.",
            ),
        ],
    },
    Feature {
        slug: "slides",
        name: "Slides",
        title: "Collaborative slides you edit and present together",
        description: "Make presentations together in Markdown, present with a presenter view, or present live to your board while you talk in a voice channel. Free.",
        heading: "Make presentations together, then present them live",
        lead: "Write slides in clean Markdown, edit them with your group, and use Present live so everyone on the board follows along on their own screen.",
        category: "BusinessApplication",
        body: include_str!("slides.md"),
        questions: &[
            (
                "Can people follow my slides on their own screens?",
                "Yes. Present live shows a Live badge on the presentation, and anyone on the board who opens it can Follow along: their screen moves with yours, and they can look back and jump back.",
            ),
            (
                "Can several people edit the same presentation?",
                "Yes. Several people can edit a presentation at once. If two people change the same slide at the same moment, the last to save wins that slide.",
            ),
            (
                "Can I share a presentation publicly?",
                "Yes. Make the slides space public and anyone with the link can page through its presentations, a slide at a time.",
            ),
        ],
    },
    Feature {
        slug: "latex",
        name: "LaTeX",
        title: "Free collaborative LaTeX editor for co-authors",
        description: "Write papers and theses together in LaTeX, free: live co-editing, XeTeX and BibTeX compiles, DOI and arXiv reference lookup, and the PDF side by side.",
        heading: "Write papers and theses together in LaTeX, with the PDF beside them",
        lead: "Multi-file LaTeX projects with live co-editing, XeTeX and BibTeX compiles, and a shared reference library that imports by DOI or arXiv id.",
        category: "EducationalApplication",
        body: include_str!("latex.md"),
        questions: &[
            (
                "Is the LaTeX editor free?",
                "Yes. LaTeX spaces are part of every SandHouse board, free, with compiling included.",
            ),
            (
                "Can co-authors edit the same file at the same time?",
                "Yes. Everyone with the document open sees each other's typing within a moment, and nobody's typing is lost or saved over. Anyone who can edit can compile, and everyone sees the new PDF.",
            ),
            (
                "Which TeX engine does it use?",
                "Documents compile with XeTeX (Tectonic) and BibTeX, with the usual journal classes. A template that only works with pdfLaTeX may need small changes.",
            ),
        ],
    },
    Feature {
        slug: "custom-apps",
        name: "Custom apps",
        title: "Custom apps with shared data for your group",
        description: "Build small tools inside your board: scoreboards, polls, reading trackers or games, in one sandboxed HTML file with data everyone on the board shares.",
        heading: "Give your board a small app of its own, in one HTML file",
        lead: "Build a reading tracker, a team scoreboard, an availability poll or a small game in a single HTML file, with live data shared by everyone on the board.",
        category: "DeveloperApplication",
        body: include_str!("custom-apps.md"),
        questions: &[
            (
                "What can a custom app store?",
                "Any JSON value under a key, shared by everyone on the board: up to 2,000 keys or 4 MB per app, with keys up to 200 characters and values up to 64 KB.",
            ),
            (
                "Can an AI assistant write the app for me?",
                "Yes. An assistant connected over MCP knows the sandhouse object and its limits, and can write the app and change its data, if your role allows it.",
            ),
        ],
    },
    Feature {
        slug: "roles-and-privacy",
        name: "Roles and privacy",
        title: "Roles, permissions and privacy for group projects",
        description: "Choose who sees every space, set permissions across up to 30 roles per board, and keep your files and account private on SandHouse.",
        heading: "Clear roles, fine-grained permissions and privacy by default",
        lead: "Start with five sensible roles, make up to 30 of your own, and choose who sees each space.",
        category: "BusinessApplication",
        body: include_str!("roles-and-privacy.md"),
        questions: &[
            (
                "Who can see what's inside a public board?",
                "Only its members. A public board shows anyone its name, description and members, and can be posted on Discover, but its channels and spaces stay with its members unless a wiki, diagrams, slides or study space is made public.",
            ),
            (
                "Can I make my own roles?",
                "Yes. A board can have up to 30 roles of its own, each with exactly the permissions you tick. Nobody can make a role that does more than their own.",
            ),
        ],
    },
    Feature {
        slug: "mcp-server",
        name: "MCP server for AI assistants",
        title: "MCP server for Claude, ChatGPT, Codex and Cursor",
        description: "Connect Claude, ChatGPT, Codex, Cursor or OpenCode to your boards with SandHouse's free MCP server, to write pages, flash cards and work items.",
        heading: "Bring your own AI assistant over MCP, only if and when you want it",
        lead: "SandHouse has no AI built into it. If you already use Claude, ChatGPT, Codex, Cursor or OpenCode, connect it to the SandHouse MCP server to handle busywork within your own permissions.",
        category: "DeveloperApplication",
        body: include_str!("mcp-server.md"),
        questions: &[
            (
                "Does SandHouse have an MCP server?",
                "Yes. The SandHouse MCP server is at https://sandhouse.app/mcp. Claude, ChatGPT, Codex, Cursor, OpenCode and other MCP clients connect to it, and you sign in through your browser.",
            ),
            (
                "Is the MCP server free?",
                "Yes. Connecting an assistant to SandHouse costs nothing. You use your own assistant, on whatever plan you have with it.",
            ),
            (
                "Do I have to use AI on SandHouse?",
                "No. Nothing in SandHouse needs AI, and MCP is off on every board until someone turns it on.",
            ),
            (
                "Can an assistant delete my group's work?",
                "No. Assistants can move things to the trash, where anyone allowed can restore them, but they can't delete anything for good, and every page edit they make is in the page's history.",
            ),
        ],
    },
    Feature {
        slug: "desktop-and-mobile",
        name: "Desktop and mobile",
        title: "SandHouse for Mac, Windows, Linux and the web",
        description: "Use SandHouse on macOS, Windows, Linux or your phone's browser. Live sync everywhere, desktop notifications, and a website built for phones.",
        heading: "Desktop apps for Mac, Windows and Linux, plus a fast mobile website",
        lead: "Pick up right where you left off on any screen. Pages, boards and chats update live without refreshing.",
        category: "BusinessApplication",
        body: include_str!("desktop-and-mobile.md"),
        questions: &[(
            "Do I need to install anything?",
            "No. SandHouse works in any modern browser, on a computer or a phone. The desktop apps add system notifications and one-click setup for AI assistants on your computer.",
        )],
    },
];

impl Feature {
    fn info(&self) -> FeatureInfo {
        FeatureInfo {
            slug: self.slug.to_owned(),
            name: self.name.to_owned(),
            title: self.title.to_owned(),
            description: self.description.to_owned(),
        }
    }
}

/// Every feature, in the index's order.
pub fn features() -> Vec<FeatureInfo> {
    FEATURES.iter().map(Feature::info).collect()
}

/// The feature at `/features/<slug>`, if there is one, with the ones
/// before and after it.
pub fn feature(slug: &str) -> Option<FeaturePage> {
    let at = FEATURES.iter().position(|feature| feature.slug == slug)?;
    let this = &FEATURES[at];
    Some(FeaturePage {
        info: this.info(),
        heading: this.heading.to_owned(),
        lead: this.lead.to_owned(),
        category: this.category.to_owned(),
        body: this.body.to_owned(),
        questions: this
            .questions
            .iter()
            .map(|(question, answer)| Question { question: (*question).to_owned(), answer: (*answer).to_owned() })
            .collect(),
        previous: at.checked_sub(1).map(|before| FEATURES[before].info()),
        next: FEATURES.get(at + 1).map(Feature::info),
    })
}

/// Each feature's Markdown, for checks that need the site's addresses too
/// (its links go somewhere: `src/site` in the app).
pub fn bodies() -> impl Iterator<Item = (&'static str, &'static str)> {
    FEATURES.iter().map(|feature| (feature.slug, feature.body))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `applicationCategory` values Google reads.
    const CATEGORIES: &[&str] = &[
        "BusinessApplication",
        "CommunicationApplication",
        "DesignApplication",
        "DeveloperApplication",
        "EducationalApplication",
        "SocialNetworkingApplication",
    ];

    #[test]
    fn features_have_unique_addresses() {
        let mut slugs: Vec<&str> = FEATURES.iter().map(|feature| feature.slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), FEATURES.len(), "slugs are unique");
        for feature in FEATURES {
            assert!(
                feature.slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{}: a slug is lowercase words and hyphens",
                feature.slug
            );
        }
    }

    #[test]
    fn features_fit_search_results_and_start_with_a_section() {
        for feature in FEATURES {
            let description = feature.description.chars().count();
            assert!((50..=155).contains(&description), "{}: description is {description} characters", feature.slug);
            assert!(feature.title.chars().count() <= 60, "{}: title is too long for results", feature.slug);
            assert!(
                CATEGORIES.contains(&feature.category),
                "{}: {} isn't a category Google reads",
                feature.slug,
                feature.category
            );
            assert!(!feature.questions.is_empty(), "{}: answer a question or two", feature.slug);
            let body = feature.body.trim_start();
            assert!(body.starts_with("## "), "{}: start with a ## section; the heading is shown already", feature.slug);
            assert!(!body.contains("\n# "), "{}: no second title; sections are ##", feature.slug);
        }
    }

    /// The house style: commas or two sentences, not em dashes.
    #[test]
    fn no_em_dashes() {
        for feature in FEATURES {
            let questions = feature.questions.iter().flat_map(|(question, answer)| [*question, *answer]);
            let texts = [feature.name, feature.title, feature.description, feature.heading, feature.lead, feature.body];
            for text in texts.into_iter().chain(questions) {
                assert!(!text.contains('—'), "{}: an em dash in {text:?}", feature.slug);
            }
        }
    }

    #[test]
    fn a_feature_links_to_its_neighbours() {
        let first = feature(FEATURES[0].slug).unwrap();
        assert!(first.previous.is_none());
        assert_eq!(first.next.unwrap().slug, FEATURES[1].slug);
        let last = feature(FEATURES[FEATURES.len() - 1].slug).unwrap();
        assert!(last.next.is_none());
        assert!(feature("no-such-feature").is_none());
    }
}
