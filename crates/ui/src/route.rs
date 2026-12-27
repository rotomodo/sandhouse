//! Every page's address, and the layouts around them.

use dioxus::prelude::*;
use uuid::Uuid;

use crate::pages::{
    About, AccessTokens, Account, AccountInfo, AccountLayout, Admin, AdminLayout, AdminReports, AdminSources,
    AdminSuspended, AdminUserPage, AdminUsers, Blog, BlogArticle, BoardLayout, BoardMembers, BoardPage,
    BoardSettingsPage, Boards, ChannelThread, DeckPage, DeckProgress, DeckQuiz, DeckQuizzes, DeckStudy, DiagramPage,
    DirectThread, Docs, DocsArticle, Download, EditQuiz, FeaturePage, Features, Feed, FeedQuery, ForgotPassword,
    Friends, History, Inbox, InboxPage, InvitePage, LatexDocPage, LegacyItems, LegacyPages, MatchSettings,
    MeetingsPage, MessagesLayout, NewBoard, NewMessage, NewPost, NewQuiz, NotFound, OAuthConsent, PageView, PostPage,
    Preferences, PresentPage, PresentationPage, Privacy, Profile, PublicDeckPage, PublicDiagramPage, PublicSlidesPage,
    PublicWiki, PublicWikiFrame, PublicWikiPage, QuizPage, Requests, ResetPassword, SignIn, SignUp, SketchPage,
    SpacePage, Support, Terms, TextChannel, Thread, Trash, Unsubscribe, VoiceChannel, Welcome, WikiReader,
    WorkItemPage,
};
use crate::shell::{Home, Shell};

#[derive(Clone, Debug, PartialEq, Routable)]
pub(crate) enum Route {
    // Every page sits in the shell: your boards, who you are, the side
    // panel (see `shell`).
    #[layout(Shell)]
    #[route("/")]
    Home {},
    #[route("/discover?:..query")]
    Feed { query: FeedQuery },
    // Write a post, on tablets and phones (laptops get a dialog,
    // `pages::NewPostButton`); `board` (an id) starts it about that
    // board.
    #[route("/post?:board")]
    NewPost { board: String },
    #[route("/p/:id")]
    PostPage { id: Uuid },
    #[route("/u/:handle")]
    Profile { handle: String },
    #[layout(AccountLayout)]
    #[route("/account?:notice")]
    Account { notice: String },
    #[route("/account/info?:notice")]
    AccountInfo { notice: String },
    #[route("/account/preferences")]
    Preferences {},
    #[route("/account/tokens")]
    AccessTokens {},
    #[route("/account/matching")]
    MatchSettings {},
    #[end_layout]
    // Static segments before `:id`, so they aren't read as an id.
    #[layout(MessagesLayout)]
    #[route("/messages")]
    Inbox {},
    #[route("/messages/requests")]
    Requests {},
    #[route("/messages/new/:handle?:about")]
    // `about=partner` starts it with a team-up request written
    // from your profile (from "Ask to team up" on Find people).
    NewMessage { handle: String, about: String },
    #[route("/messages/:id")]
    Thread { id: Uuid },
    #[route("/messages/:id/t/:thread")]
    DirectThread { id: Uuid, thread: Uuid },
    #[end_layout]
    // The admin pages, Django admin's way: a sidebar of sections,
    // lists narrowed by filters in the address, a page per account
    // (`pages::admin`). Web only; the apps stand in for them.
    #[nest("/admin")]
    #[layout(AdminLayout)]
    #[route("/")]
    Admin {},
    #[route("/reports")]
    AdminReports {},
    #[route("/suspended")]
    AdminSuspended {},
    // Every filter is a `models::admin::UserFilter` field's
    // slug; empty is no filter.
    #[route("/users?:q&:source&:sign_in&:status&:joined")]
    AdminUsers { q: String, source: String, sign_in: String, status: String, joined: String },
    #[route("/users/:user")]
    AdminUserPage { user: Uuid },
    // `since` is a `models::admin::Since` slug, "all", or
    // empty for the past 30 days.
    #[route("/sources?:since")]
    AdminSources { since: String },
    #[end_layout]
    #[end_nest]
    // Friends are in Messages now; this keeps old links working.
    #[route("/friends")]
    Friends {},
    #[route("/inbox")]
    InboxPage {},
    #[route("/boards")]
    Boards {},
    #[route("/boards/new")]
    NewBoard {},
    // Where an invite link or email leads: see the board, and join
    // (`pages::invite`).
    #[route("/invite/:code")]
    InvitePage { code: String },
    // Inside a board: its side panel (channels and project spaces) and
    // what's open next to it. Non-members only ever see the overview.
    #[nest("/boards/:id")]
    #[layout(BoardLayout)]
    #[route("/")]
    BoardPage { id: Uuid },
    // The board's settings, for those whose role has
    // something to change there; `tab` picks the section
    // (`settings::Tab`), the first when empty.
    #[route("/settings?:tab")]
    BoardSettingsPage { id: Uuid, tab: String },
    // Everyone on it with their role, for those who don't
    // manage members (who do it in the settings' Members tab;
    // `board::members`).
    #[route("/members")]
    BoardMembers { id: Uuid },
    #[route("/c/:channel")]
    TextChannel { id: Uuid, channel: Uuid },
    // A text channel with a thread open beside it: where the
    // inbox and notifications of replies lead.
    #[route("/c/:channel/t/:thread")]
    ChannelThread { id: Uuid, channel: Uuid, thread: Uuid },
    #[route("/v/:channel")]
    VoiceChannel { id: Uuid, channel: Uuid },
    // What's on now and coming up, to schedule and answer.
    #[route("/meetings")]
    MeetingsPage { id: Uuid },
    // A project space; what it shows depends on its kind. For
    // todo boards, `layout` is "list" or "kanban"; anything
    // else (usually nothing) is the one you last used. For
    // document spaces, `folder` is the folder open in it.
    #[route("/s/:space?:folder&:layout")]
    SpacePage { id: Uuid, space: Uuid, folder: Option<Uuid>, layout: String },
    // Where work items and pages were before spaces: to the
    // board's first todo board or pages space.
    #[route("/items?:layout")]
    LegacyItems { id: Uuid, layout: String },
    #[route("/items/:number")]
    WorkItemPage { id: Uuid, number: i32 },
    #[route("/pages")]
    LegacyPages { id: Uuid },
    // Everything in the trash: spaces, pages, work items, decks.
    #[route("/trash")]
    Trash { id: Uuid },
    // A page of any space, to read and edit, and its history.
    #[route("/pages/:page")]
    PageView { id: Uuid, page: Uuid },
    #[route("/pages/:page/history")]
    History { id: Uuid, page: Uuid },
    // A wiki's page, read like a docs site.
    #[route("/wiki/:page")]
    WikiReader { id: Uuid, page: Uuid },
    // A study space's deck; studying it (`mode` "all", or
    // anything else for what's due); everyone's progress; a
    // quick quiz from its cards; and its saved quizzes, to
    // take and change.
    #[route("/decks/:deck")]
    DeckPage { id: Uuid, deck: Uuid },
    #[route("/decks/:deck/study?:mode")]
    DeckStudy { id: Uuid, deck: Uuid, mode: String },
    #[route("/decks/:deck/progress")]
    DeckProgress { id: Uuid, deck: Uuid },
    #[route("/decks/:deck/quiz")]
    DeckQuiz { id: Uuid, deck: Uuid },
    #[route("/decks/:deck/quizzes")]
    DeckQuizzes { id: Uuid, deck: Uuid },
    #[route("/decks/:deck/quizzes/new")]
    NewQuiz { id: Uuid, deck: Uuid },
    #[route("/decks/:deck/quizzes/:quiz")]
    QuizPage { id: Uuid, deck: Uuid, quiz: Uuid },
    #[route("/decks/:deck/quizzes/:quiz/edit")]
    EditQuiz { id: Uuid, deck: Uuid, quiz: Uuid },
    // A diagram space's diagram, to draw on.
    #[route("/diagrams/:diagram")]
    DiagramPage { id: Uuid, diagram: Uuid },
    // A draw space's sketch, to draw on.
    #[route("/sketches/:sketch")]
    SketchPage { id: Uuid, sketch: Uuid },
    // A slide space's presentation, to edit; and presenting it:
    // `view` "presenter" for the presenter's own window,
    // "follow" for someone else's live presentation, anything
    // else for the room. `slide` is where it starts.
    #[route("/presentations/:presentation")]
    PresentationPage { id: Uuid, presentation: Uuid },
    #[route("/presentations/:presentation/present?:view&:slide")]
    PresentPage { id: Uuid, presentation: Uuid, view: String, slide: String },
    // A LaTeX space's document: its files, the editor and the PDF.
    #[route("/latex/:doc")]
    LatexDocPage { id: Uuid, doc: Uuid },
    #[end_layout]
    #[end_nest]
    // A public space, for anyone with the link, signed in or not: a
    // wiki's first page, or what's in a diagram, slides or study space;
    // and a page (a wiki's, or a study space's note). One layout shows
    // both (`PublicWikiFrame`), so going between them changes the page
    // in place.
    #[layout(PublicWikiFrame)]
    #[route("/w/:space")]
    PublicWiki { space: Uuid },
    #[route("/w/:space/:page")]
    PublicWikiPage { space: Uuid, page: Uuid },
    #[end_layout]
    // What's in a public diagram, slides or study space, on its own
    // (`pages::public_items`).
    #[route("/diagrams/:diagram")]
    PublicDiagramPage { diagram: Uuid },
    #[route("/slides/:presentation?:slide")]
    PublicSlidesPage { presentation: Uuid, slide: String },
    #[route("/decks/:deck")]
    PublicDeckPage { deck: Uuid },
    // The help centre: articles on how to use SandHouse (`pages::docs`).
    #[route("/docs")]
    Docs {},
    #[route("/docs/:slug")]
    DocsArticle { slug: String },
    // Guides for people searching the web (`pages::blog`). Only on the
    // website: in the apps these are "not found", and nothing links here.
    #[route("/blog")]
    Blog {},
    #[route("/blog/:slug")]
    BlogArticle { slug: String },
    // What SandHouse does, a page per feature (`pages::features`). Only
    // on the website, like the blog.
    #[route("/features")]
    Features {},
    #[route("/features/:slug")]
    FeaturePage { slug: String },
    // What SandHouse is, for newcomers and search engines.
    #[route("/about")]
    About {},
    // Getting help: the contact form (the App Store's support URL).
    #[route("/support")]
    Support {},
    // The desktop apps' downloads (`pages::download`).
    #[route("/download")]
    Download {},
    #[route("/privacy")]
    Privacy {},
    #[route("/terms")]
    Terms {},
    #[route("/signin?:error")]
    SignIn { error: String },
    #[route("/signup?:error")]
    SignUp { error: String },
    // Where a new account lands; outside the shell, like signing up.
    #[route("/welcome?:notice")]
    Welcome { notice: String },
    #[route("/forgot?:sent")]
    ForgotPassword { sent: String },
    #[route("/reset?:token&:error")]
    ResetPassword { token: String, error: String },
    // The link in the emails about unopened notices.
    #[route("/unsubscribe?:token&:done&:error")]
    Unsubscribe { token: String, done: String, error: String },
    // Where an app connecting over OAuth asks to work in your boards
    // (`backend::oauth`).
    #[route("/oauth/consent/:id")]
    OAuthConsent { id: Uuid },
    #[route("/:..segments")]
    NotFound { segments: Vec<String> },
}
