-- Sign in with Apple: the refresh token traded for each sign-in's one-time
-- code, kept so deleting the account can revoke it, which App Review
-- requires (backend::auth::apple). NULL for Google, and for Apple sign-ins
-- whose code couldn't be traded.
ALTER TABLE user_identities ADD COLUMN refresh_token TEXT;
