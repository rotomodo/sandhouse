-- Guests: someone who starts a board without signing in. A guest is a users
-- row with no email, signed in on that one device by an ordinary session
-- (the `ant_session` cookie). Only board server functions let a guest in
-- (`BoardUser`); everywhere else they count as signed out. Signing in or up
-- on that device moves what the guest made to the account and deletes the
-- guest (`merge_guest`).

ALTER TABLE users ADD COLUMN is_guest BOOLEAN NOT NULL DEFAULT false;

-- Guests have no email (''), so only accounts' emails are unique.
DROP INDEX users_email_key;
CREATE UNIQUE INDEX users_email_key ON users (lower(email)) WHERE NOT is_guest;
ALTER TABLE users ADD CONSTRAINT users_guest_email_check CHECK (is_guest = (email = ''));

-- For the daily sweep of guests whose sessions have all expired.
CREATE INDEX users_guests_idx ON users (id) WHERE is_guest;

-- Moves everything that's `guest`'s to `account`, then deletes `guest`.
-- Goes through every column referencing users(id), so tables added later
-- are covered without touching this. The guest's sign-in rows go first:
-- the guest's session must not become a session for the account. A table
-- where moving would clash with a row the account already has keeps the
-- guest's rows, which go with the guest.
CREATE FUNCTION merge_guest(guest UUID, account UUID) RETURNS void
LANGUAGE plpgsql AS $$
DECLARE
    ref RECORD;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM users WHERE id = guest AND is_guest) THEN
        RAISE EXCEPTION 'merge_guest: % is not a guest', guest;
    END IF;
    IF guest = account THEN
        RETURN;
    END IF;

    DELETE FROM sessions WHERE user_id = guest;

    FOR ref IN
        SELECT c.conrelid::regclass AS tbl, a.attname AS col
        FROM pg_constraint c
        JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
        WHERE c.contype = 'f'
          AND c.confrelid = 'users'::regclass
          AND cardinality(c.conkey) = 1
    LOOP
        BEGIN
            EXECUTE format('UPDATE %s SET %I = $2 WHERE %I = $1', ref.tbl, ref.col, ref.col)
                USING guest, account;
        EXCEPTION WHEN unique_violation OR check_violation OR exclusion_violation THEN
            NULL;
        END;
    END LOOP;

    DELETE FROM users WHERE id = guest;
END;
$$;
