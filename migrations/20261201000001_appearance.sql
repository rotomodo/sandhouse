-- The rest of someone's look (models::theme::Appearance), beside the light
-- or dark choice already in user_settings.theme: the colors they picked and
-- their text size. Stored as slugs without a CHECK, so adding a theme needs
-- no migration; the app reads one it doesn't know as the default.
ALTER TABLE user_settings
    ADD COLUMN color_theme TEXT NOT NULL DEFAULT 'sandhouse',
    ADD COLUMN text_size   TEXT NOT NULL DEFAULT 'normal';
