//! Emails about inbox notices left unopened: someone with a notice unread
//! for a day (`db::inbox_emails::AFTER_HOURS`) gets one email telling of
//! every such notice, at most one a day. One of the background jobs
//! (`jobs`), run only with email set up.
//!
//! Each email carries an unsubscribe link (`/unsubscribe`, a page with a
//! button, so mail scanners opening links don't unsubscribe anyone) and
//! the `List-Unsubscribe` headers mail apps' own button posts to
//! (`routes::email`). Preferences turns them back on. Notices are said the
//! way pushes say them (`push::render`).

use std::{sync::Arc, time::Duration};

use sqlx::{PgPool, types::Uuid};

use crate::{
    db::{self, inbox_emails::Digest},
    mail::Mailer,
    push,
};

/// How often the job looks for people due an email.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// People emailed per look, at most.
const BATCH: i64 = 200;
/// Notices listed in one email; the rest are counted.
const LISTED: usize = 10;

/// Sends the emails, for good.
pub async fn run(db: PgPool, mailer: Arc<Mailer>, public_url: String) {
    loop {
        match send_due(&db, &mailer, &public_url).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "emailed people about unopened notices"),
            Err(err) => tracing::warn!("emailing about unopened notices: {err}"),
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// One look: claims and sends each email due. One that fails to send is
/// logged and not tried again, like every other email.
async fn send_due(db: &PgPool, mailer: &Mailer, public_url: &str) -> sqlx::Result<u64> {
    let mut sent = 0;
    for user in db::inbox_emails::due(db, BATCH).await? {
        let Some(digest) = db::inbox_emails::claim(db, user).await? else {
            continue;
        };
        let email = Email::new(&digest, public_url);
        match mailer.send_unsubscribable(&digest.email, &email.subject, email.body, &email.one_click).await {
            Ok(()) => sent += 1,
            Err(err) => tracing::error!(user_id = %user, "sending an email about unopened notices: {err:#}"),
        }
    }
    Ok(sent)
}

/// The page with the unsubscribe button, for the link in the email.
pub fn unsubscribe_page(public_url: &str, token: Uuid) -> String {
    format!("{public_url}/unsubscribe?token={token}")
}

/// What mail apps' unsubscribe button posts to.
pub fn one_click_url(public_url: &str, token: Uuid) -> String {
    format!("{public_url}/api/email/unsubscribe?token={token}")
}

/// One email, as sent.
struct Email {
    subject: String,
    body: String,
    one_click: String,
}

impl Email {
    fn new(digest: &Digest, public_url: &str) -> Self {
        let said: Vec<_> = digest.notices.iter().filter_map(push::render).collect();
        let subject = match said.as_slice() {
            [one] => format!("{} · {}", one.body, one.title),
            many => format!("{} notifications waiting on SandHouse", many.len()),
        };
        let listed: String = said
            .iter()
            .take(LISTED)
            .map(|notice| format!("{}: {}\n{public_url}{}\n\n", notice.title, notice.body, notice.path))
            .collect();
        let more = match said.len().saturating_sub(LISTED) {
            0 => String::new(),
            1 => "And 1 more.\n\n".to_owned(),
            more => format!("And {more} more.\n\n"),
        };
        let body = format!(
            "Hi,\n\n\
             This has been waiting in your SandHouse inbox for a day:\n\n\
             {listed}{more}\
             Your inbox: {public_url}/inbox\n\n\
             Don't want these emails? Unsubscribe: {}\n\n\
             SandHouse\n",
            unsubscribe_page(public_url, digest.token),
        );
        let body = if said.len() > 1 { body.replacen("This has been", "These have been", 1) } else { body };
        Email { subject, body, one_click: one_click_url(public_url, digest.token) }
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::db::push::NoticeRow;

    fn joined(who: &str) -> NoticeRow {
        NoticeRow {
            created_at: Utc::now(),
            who: Some(who.to_owned()),
            kind: Some("member_joined".to_owned()),
            board_id: Some(Uuid::nil()),
            board_name: Some("Garden".to_owned()),
            ..NoticeRow::default()
        }
    }

    fn digest(notices: Vec<NoticeRow>) -> Digest {
        Digest { email: "a@example.com".to_owned(), token: Uuid::nil(), notices }
    }

    #[test]
    fn one_notice_is_the_subject() {
        let email = Email::new(&digest(vec![joined("ann")]), "https://sandhouse.app");
        assert_eq!(email.subject, "ann joined · Garden");
        assert!(email.body.contains("This has been waiting"));
        assert!(email.body.contains(&format!("Garden: ann joined\nhttps://sandhouse.app/boards/{}", Uuid::nil())));
        assert!(email.body.contains(&format!("https://sandhouse.app/unsubscribe?token={}", Uuid::nil())));
        assert_eq!(email.one_click, format!("https://sandhouse.app/api/email/unsubscribe?token={}", Uuid::nil()));
    }

    #[test]
    fn many_are_counted_past_the_listed() {
        let notices = (0..LISTED + 2).map(|n| joined(&format!("user{n}"))).collect();
        let email = Email::new(&digest(notices), "https://sandhouse.app");
        assert_eq!(email.subject, format!("{} notifications waiting on SandHouse", LISTED + 2));
        assert!(email.body.contains("These have been waiting"));
        assert!(email.body.contains("And 2 more."));
        assert!(!email.body.contains(&format!("user{}", LISTED)));
    }
}
