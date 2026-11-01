-- Templates: any page can be marked as one, from its ⋯ menu, and new
-- pages made from it (backend::actions::pages::create_from_template): a
-- copy of it and the pages under it, its placeholders ({{date}}, {{time}},
-- {{me}}) filled in (models::page::TemplateFill), the copies not templates
-- themselves. A template stays where it is in its space's tree; nothing
-- else is made for them. The editor's /template puts one's text in a page.
-- Marking one isn't editing it: it moves neither `version` nor
-- `updated_at` (their triggers are on the title and body), but the side
-- panel hears of it, as it does of a new title.
ALTER TABLE board_pages ADD COLUMN is_template BOOLEAN NOT NULL DEFAULT false;

DROP TRIGGER board_pages_changed ON board_pages;
CREATE TRIGGER board_pages_changed AFTER UPDATE ON board_pages
    FOR EACH ROW
    WHEN ((OLD.title, OLD.emoji, OLD.is_template, OLD.parent_id, OLD.position, OLD.trashed_at, OLD.space_id)
          IS DISTINCT FROM (NEW.title, NEW.emoji, NEW.is_template, NEW.parent_id, NEW.position, NEW.trashed_at, NEW.space_id))
    EXECUTE FUNCTION board_nav_changed();
