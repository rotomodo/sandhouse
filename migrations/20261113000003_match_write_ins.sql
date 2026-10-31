-- "Other" on the match card's roles screen: a role someone brings or is
-- looking for that isn't on the list, typed in (models::matching::write_in).
-- Empty for none. It takes one of the 3 role slots, so the limit now
-- counts it too.
ALTER TABLE user_match_profiles
    ADD COLUMN brings_other TEXT NOT NULL DEFAULT '' CHECK (char_length(brings_other) <= 40),
    ADD COLUMN seeks_other  TEXT NOT NULL DEFAULT '' CHECK (char_length(seeks_other) <= 40),
    ADD CONSTRAINT user_match_profiles_brings_max
        CHECK (cardinality(brings) + (brings_other <> '')::int <= 3),
    ADD CONSTRAINT user_match_profiles_seeks_max
        CHECK (cardinality(seeks) + (seeks_other <> '')::int <= 3);
