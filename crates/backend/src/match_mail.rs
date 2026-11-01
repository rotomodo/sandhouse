//! The two match emails, checked every few minutes: the one reminder to
//! finish an incomplete match card, two days after signing up, and
//! "Tell me when one joins", the first time someone who asked has an
//! exact match. Each goes once, however many servers run this (see
//! `db::match_mail`). One of the `jobs`; only runs with email set up.

use std::{sync::Arc, time::Duration};

use sqlx::PgPool;
use tokio::task::JoinHandle;

use models::matching::ranking::names;

use crate::{
    db::{self, match_mail::Recipient},
    embed::MODEL_ID,
    mail::Mailer,
};

const EVERY: Duration = Duration::from_secs(10 * 60);
/// How many of each to handle per round.
const BATCH: i64 = 50;

pub fn spawn(db: PgPool, mailer: Arc<Mailer>, public_url: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match remind(&db, &mailer, &public_url).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "sent match card reminders"),
                Err(err) => tracing::warn!("sending match card reminders: {err}"),
            }
            match alert(&db, &mailer, &public_url).await {
                Ok(0) => {}
                Ok(count) => tracing::info!(count, "sent match alerts"),
                Err(err) => tracing::warn!("sending match alerts: {err}"),
            }
            tokio::time::sleep(EVERY).await;
        }
    })
}

async fn remind(db: &PgPool, mailer: &Arc<Mailer>, public_url: &str) -> sqlx::Result<usize> {
    let due = db::match_mail::claim_reminders(db, BATCH).await?;
    for who in &due {
        mailer.send(&who.email, "Finish your SandHouse match card", reminder(who, public_url));
    }
    Ok(due.len())
}

async fn alert(db: &PgPool, mailer: &Arc<Mailer>, public_url: &str) -> sqlx::Result<usize> {
    let mut sent = 0;
    for who in db::match_mail::alerts_to_check(db, BATCH).await? {
        let matches = db::match_profiles::matches_for(db, MODEL_ID, who.id).await?;
        db::match_mail::checked_alert(db, who.id).await?;
        let Some(matches) = matches else {
            continue;
        };
        if matches.exact.is_empty() || !db::match_mail::claim_alert(db, who.id).await? {
            continue;
        }
        let first: Vec<&str> = matches.exact.iter().take(3).map(|m| m.person.user.display_name()).collect();
        let body = match_found(&who, &names(&matches.looking_for), &first, public_url);
        mailer.send(&who.email, "Someone on SandHouse fits what you're looking for", body);
        sent += 1;
    }
    Ok(sent)
}

fn greeting(who: &Recipient) -> String {
    who.username.as_deref().map_or_else(|| "Hi,".to_owned(), |name| format!("Hi {name},"))
}

fn reminder(who: &Recipient, public_url: &str) -> String {
    format!(
        "{}\n\n\
         You started your SandHouse match card but didn't finish it, so you're not in anyone's matches yet.\n\n\
         It takes about 2 minutes: say what you bring and what you're looking for, and we'll show you people who fit.\n\n\
         {public_url}/welcome\n\n\
         This is the only reminder we'll send.",
        greeting(who),
    )
}

fn match_found(who: &Recipient, wanted: &str, first: &[&str], public_url: &str) -> String {
    format!(
        "{}\n\n\
         You asked us to tell you when someone joins who fits what you're looking for ({wanted}). \
         Now someone does: {}.\n\n\
         See your matches:\n{public_url}/discover?view=matches\n\n\
         That's the only email for this. To hear about the next one, ask again from your matches.",
        greeting(who),
        first.join(", "),
    )
}

#[cfg(test)]
mod tests {
    use sqlx::types::Uuid;

    use super::*;

    fn maya() -> Recipient {
        Recipient { id: Uuid::nil(), email: "maya@test.invalid".into(), username: Some("maya".into()) }
    }

    #[test]
    fn the_reminder_links_back_to_the_card() {
        let body = reminder(&maya(), "https://sandhouse.app");
        assert!(body.starts_with("Hi maya,"));
        assert!(body.contains("https://sandhouse.app/welcome"));
        let nameless = Recipient { username: None, ..maya() };
        assert!(reminder(&nameless, "x").starts_with("Hi,"));
    }

    #[test]
    fn the_alert_names_who_joined() {
        let body = match_found(&maya(), "marketing", &["leo", "sam"], "https://sandhouse.app");
        assert!(body.contains("(marketing)"));
        assert!(body.contains("Now someone does: leo, sam."));
        assert!(body.contains("https://sandhouse.app/discover?view=matches"));
    }
}
