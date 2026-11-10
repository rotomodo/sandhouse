-- Work items' bodies as space documents (`models::work_item::WORK_ITEM`;
-- docs/plans/document-store.md): the title, description and checklists
-- people write are a document with the item's id, and the row keeps what's
-- queried and notified on (number, state, priority, assignee, due date,
-- labels, cycle), plus a copy of the title and description written with
-- every change to the document (`db::space_docs::save`), which search,
-- links and the inbox read. Rust moves the old rows over (`ant-worker
-- migrate`, `backend::migrate`); `work_item_checklists` and
-- `work_item_subitems` stay, unread, until a later migration drops them.

-- The last text edited together outside space documents was work items'
-- descriptions (`db::docs`). Their documents only ever held what the row
-- has, so they go, with what kept them.
DROP TRIGGER work_items_forget_doc ON work_items;
DROP TRIGGER board_pages_forget_doc ON board_pages;
DROP TRIGGER latex_files_forget_doc ON latex_files;
DROP FUNCTION forget_doc();
DROP TABLE doc_edits;
DROP TABLE docs;
DROP TYPE doc_kind;

-- The description's version told `db::docs` it was written some other way.
DROP TRIGGER work_items_bump ON work_items;
DROP FUNCTION work_item_bump();
ALTER TABLE work_items DROP COLUMN version;

-- A work item's body is kind `work-item`, as `item:` links name it.
ALTER TABLE space_docs DROP CONSTRAINT space_docs_kind_check;
ALTER TABLE space_docs ADD CONSTRAINT space_docs_kind_check CHECK (kind ~ '^[a-z][a-z_-]{0,31}$');
