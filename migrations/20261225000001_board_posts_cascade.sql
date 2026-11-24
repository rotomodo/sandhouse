-- Deleting a board deletes the posts about it, rather than leaving them up
-- without it (20261014000001_boards.sql had `ON DELETE SET NULL`). Their
-- responses, comments, likes, embeddings and events go with them, as when
-- a post is removed; conversations started from one keep going without it.
-- Unlinking a post (`db::boards::unlink_post`) still keeps the post.
ALTER TABLE posts
    DROP CONSTRAINT posts_board_id_fkey,
    ADD CONSTRAINT posts_board_id_fkey FOREIGN KEY (board_id) REFERENCES boards (id) ON DELETE CASCADE;
