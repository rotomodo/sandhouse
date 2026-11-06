-- Uploaded files' bytes leave the tables they belong to (backend::files).
-- Each kind of upload keeps an `object_key` instead, and the bytes live in
-- R2 under that key:
--
--   users/<user>/avatar/<uuid>                  user_avatars
--   users/<user>/posts/<id>                     post_images
--   boards/<board>/<icon|background>/<uuid>     board_images
--   boards/<board>/pictures/<id>                card_images
--   boards/<board>/channels/<channel>/<id>      channel_files
--   boards/<board>/latex/<doc>/files/<uuid>     latex_files (pictures, fonts)
--   boards/<board>/latex/<doc>/builds/<uuid>    latex_builds (the PDF)
--
-- A key is never written twice: a new avatar, board picture, LaTeX file or
-- PDF gets a new key, and the old object is deleted. So any copy of an
-- object can be cached for good, and everything of a board is under its
-- own prefix (one rule, or one token, for a CDN in front of it).
--
-- Without R2 (a dev machine, CI) the bytes go in `stored_objects` instead,
-- by the same key. That's also where this migration puts what's already
-- here; once R2 is set up, the background job moves them there
-- (jobs::stored_files) and the table empties.
--
-- R2 can't hear about deletes in here, so a trigger on every table with an
-- `object_key` notes each key that goes (its row deleted, or a new key in
-- its place): one still in `stored_objects` is deleted there; any other is
-- in R2 and is queued in `stored_files_gone` for the job to delete.

CREATE TABLE stored_objects (
    key          TEXT        PRIMARY KEY,
    content_type TEXT        NOT NULL,
    data         BYTEA       NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A row's `object_key` (the column named by the trigger's argument) gone.
CREATE FUNCTION stored_object_gone() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    old_key TEXT := to_jsonb(OLD) ->> TG_ARGV[0];
BEGIN
    IF old_key IS NULL OR (TG_OP = 'UPDATE' AND old_key IS NOT DISTINCT FROM to_jsonb(NEW) ->> TG_ARGV[0]) THEN
        RETURN NULL;
    END IF;
    DELETE FROM stored_objects WHERE key = old_key;
    IF NOT FOUND THEN
        INSERT INTO stored_files_gone (object_key) VALUES (old_key) ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END $$;

-- Avatars.
ALTER TABLE user_avatars ADD COLUMN object_key TEXT UNIQUE;
UPDATE user_avatars SET object_key = 'users/' || user_id || '/avatar/' || gen_random_uuid();
INSERT INTO stored_objects (key, content_type, data) SELECT object_key, content_type, data FROM user_avatars;
ALTER TABLE user_avatars DROP COLUMN data, ALTER COLUMN object_key SET NOT NULL;
CREATE TRIGGER user_avatars_object_gone AFTER DELETE OR UPDATE OF object_key ON user_avatars
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');

-- Post pictures.
ALTER TABLE post_images ADD COLUMN object_key TEXT UNIQUE;
UPDATE post_images SET object_key = 'users/' || uploader_id || '/posts/' || id;
INSERT INTO stored_objects (key, content_type, data) SELECT object_key, content_type, data FROM post_images;
ALTER TABLE post_images DROP COLUMN data, ALTER COLUMN object_key SET NOT NULL;
CREATE TRIGGER post_images_object_gone AFTER DELETE OR UPDATE OF object_key ON post_images
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');

-- Board pictures.
ALTER TABLE board_images ADD COLUMN object_key TEXT UNIQUE;
UPDATE board_images SET object_key = 'boards/' || board_id || '/' || kind || '/' || gen_random_uuid();
INSERT INTO stored_objects (key, content_type, data) SELECT object_key, content_type, data FROM board_images;
ALTER TABLE board_images DROP COLUMN data, ALTER COLUMN object_key SET NOT NULL;
CREATE TRIGGER board_images_object_gone AFTER DELETE OR UPDATE OF object_key ON board_images
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');

-- Pictures on cards, pages, work items and slides.
ALTER TABLE card_images ADD COLUMN object_key TEXT UNIQUE;
UPDATE card_images SET object_key = 'boards/' || board_id || '/pictures/' || id;
INSERT INTO stored_objects (key, content_type, data) SELECT object_key, content_type, data FROM card_images;
ALTER TABLE card_images DROP COLUMN data, ALTER COLUMN object_key SET NOT NULL;
CREATE TRIGGER card_images_object_gone AFTER DELETE OR UPDATE OF object_key ON card_images
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');

-- Files sent in channels: those kept in channel_file_data get a key too.
-- Those already in R2 keep theirs (`channel-files/<id>`, from before).
UPDATE channel_files f SET object_key = 'boards/' || c.board_id || '/channels/' || c.id || '/' || f.id
FROM board_channels c
WHERE c.id = f.channel_id AND f.object_key IS NULL;
INSERT INTO stored_objects (key, content_type, data)
SELECT f.object_key, f.content_type, d.data FROM channel_files f JOIN channel_file_data d ON d.file_id = f.id;
DROP TABLE channel_file_data;
ALTER TABLE channel_files ALTER COLUMN object_key SET NOT NULL;
DROP TRIGGER channel_file_gone ON channel_files;
DROP FUNCTION channel_file_gone();
CREATE TRIGGER channel_files_object_gone AFTER DELETE OR UPDATE OF object_key ON channel_files
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');

-- LaTeX documents' files: text stays in `body` (it's edited together);
-- anything else (pictures, fonts, PDFs) is an object, its size kept here.
ALTER TABLE latex_files
    ADD COLUMN object_key TEXT UNIQUE,
    ADD COLUMN data_size BIGINT CHECK (data_size BETWEEN 0 AND 20971520);
UPDATE latex_files f
SET object_key = 'boards/' || d.board_id || '/latex/' || d.id || '/files/' || gen_random_uuid(),
    data_size = octet_length(f.data)
FROM latex_docs d
WHERE d.id = f.doc_id AND f.data IS NOT NULL;
INSERT INTO stored_objects (key, content_type, data)
SELECT object_key, 'application/octet-stream', data FROM latex_files WHERE data IS NOT NULL;

-- Bumped on a new object as it was on new bytes.
CREATE OR REPLACE FUNCTION latex_file_bump() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.body IS DISTINCT FROM OLD.body OR NEW.object_key IS DISTINCT FROM OLD.object_key THEN
        NEW.version := OLD.version + 1;
        NEW.updated_at := now();
    END IF;
    RETURN NEW;
END $$;

ALTER TABLE latex_files
    DROP CONSTRAINT latex_files_check,
    DROP CONSTRAINT latex_files_data_check,
    DROP COLUMN data,
    ADD CONSTRAINT latex_files_text_or_object
        CHECK ((body IS NULL) <> (object_key IS NULL) AND (object_key IS NULL) = (data_size IS NULL));
CREATE TRIGGER latex_files_object_gone AFTER DELETE OR UPDATE OF object_key ON latex_files
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('object_key');

-- LaTeX documents' last compile's PDF.
ALTER TABLE latex_builds ADD COLUMN pdf_key TEXT UNIQUE;
UPDATE latex_builds b SET pdf_key = 'boards/' || d.board_id || '/latex/' || d.id || '/builds/' || gen_random_uuid()
FROM latex_docs d
WHERE d.id = b.doc_id AND b.pdf IS NOT NULL;
INSERT INTO stored_objects (key, content_type, data)
SELECT pdf_key, 'application/pdf', pdf FROM latex_builds WHERE pdf IS NOT NULL;
ALTER TABLE latex_builds DROP COLUMN pdf;
CREATE TRIGGER latex_builds_object_gone AFTER DELETE OR UPDATE OF pdf_key ON latex_builds
    FOR EACH ROW EXECUTE FUNCTION stored_object_gone('pdf_key');
