-- Private spaces: a space only one member sees, like personal notes in a
-- study group's board (models::space::Space::private). `private_to` is
-- that member; NULL for a space the whole board shares. Any member can
-- add one; only its creator can make a shared space private, and sharing
-- it again takes `spaces.manage` (api::spaces).
--
-- Deleting the account deletes their private spaces with it: nobody else
-- could ever open them. Leaving the board keeps them, out of sight, for if
-- they come back.
ALTER TABLE spaces
    ADD COLUMN private_to UUID REFERENCES users (id) ON DELETE CASCADE,
    -- A public wiki is readable by anyone with the link; a private space
    -- by one member. Not both.
    ADD CONSTRAINT spaces_private_not_public CHECK (private_to IS NULL OR NOT is_public);
