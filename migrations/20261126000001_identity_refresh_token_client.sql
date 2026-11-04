-- Sign in with Apple: which of our Apple client ids issued the refresh
-- token, since revoking it has to name the same one. The apps' sheet
-- signs in as the App ID (app.sandhouse), the Mac app's browser sign-in as
-- the Services ID (backend::auth::apple). NULL for tokens kept before
-- this, all from the sheet.
ALTER TABLE user_identities ADD COLUMN refresh_token_client TEXT;
