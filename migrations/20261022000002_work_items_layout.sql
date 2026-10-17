-- Whether someone last looked at work items as a list or a kanban, so the
-- side panel's "Work items" opens it that way again.
CREATE TYPE work_items_layout AS ENUM ('list', 'kanban');

ALTER TABLE user_settings
    ADD COLUMN IF NOT EXISTS work_items_layout work_items_layout NOT NULL DEFAULT 'list';
