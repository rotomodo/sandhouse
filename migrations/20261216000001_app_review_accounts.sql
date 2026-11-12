-- Two accounts for Apple's App Review: the sign-in on the App Store Connect
-- version page, and a second one for trying a voice call between two people.
-- Email + password with the email already verified, so a reviewer signs
-- straight in. The password isn't here, only its Argon2id hash; it's kept
-- in build/prod/certs/app-review.txt (gitignored). To change it, hash a new
-- one and UPDATE user_passwords; this migration won't run again.
--
-- Fixed ids and ON CONFLICT DO NOTHING, so a database where either email
-- was already taken just keeps that account.
INSERT INTO users (id, username, email, email_verified) VALUES
    ('a99e0000-0000-4000-8000-000000000001', 'appreview',  'appreview@sandhouse.app',  true),
    ('a99e0000-0000-4000-8000-000000000002', 'appreview2', 'appreview2@sandhouse.app', true)
ON CONFLICT DO NOTHING;

INSERT INTO user_passwords (user_id, hash)
SELECT id, '$argon2id$v=19$m=19456,t=2,p=1$hFCKTgrIxyuPrI57G03EYg$x0Q6+MCT6kDvHEClHW6OuNDC/LogDlWQXTBQwPerfXQ'
FROM users
WHERE id IN ('a99e0000-0000-4000-8000-000000000001', 'a99e0000-0000-4000-8000-000000000002')
ON CONFLICT DO NOTHING;
