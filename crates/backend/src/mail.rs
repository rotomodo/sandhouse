//! Outgoing email (plain text, with an HTML copy) over SMTP: Resend in
//! prod, Mailpit in dev (see build/dev/docker-compose.yml), or nothing, in
//! which case callers log what they would have sent.

use std::{env, sync::Arc};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{
        Mailbox, MessageBuilder, MultiPart,
        header::{HeaderName, HeaderValue},
    },
    transport::smtp::authentication::Credentials,
};
use models::web::html_escape;

pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl Mailer {
    /// `None` (with a log line) when SMTP_HOST isn't set or the settings
    /// don't parse, so the server still starts without email.
    ///
    /// - SMTP_HOST, SMTP_PORT (default: 465, 587 or 25 to match SMTP_TLS)
    /// - SMTP_TLS: `tls` (the default; TLS from the first byte, port 465),
    ///   `starttls` (port 587), or `none` (Mailpit only, never over the internet)
    /// - SMTP_USERNAME / SMTP_PASSWORD, when the server wants them
    /// - MAIL_FROM, e.g. `SandHouse <hello@mail.sandhouse.app>`
    pub fn from_env() -> Option<Arc<Self>> {
        let Ok(host) = env::var("SMTP_HOST") else {
            tracing::warn!("SMTP_HOST not set; emails are logged instead of sent");
            return None;
        };
        match Self::new(&host) {
            Ok(mailer) => Some(Arc::new(mailer)),
            Err(err) => {
                tracing::error!("email disabled, bad SMTP settings: {err}");
                None
            }
        }
    }

    fn new(host: &str) -> anyhow::Result<Self> {
        let tls = env::var("SMTP_TLS").unwrap_or_else(|_| "tls".into());
        let (builder, default_port) = match tls.as_str() {
            "tls" => (AsyncSmtpTransport::<Tokio1Executor>::relay(host)?, 465),
            "starttls" => (AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)?, 587),
            "none" => (AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host), 25),
            other => anyhow::bail!("SMTP_TLS must be tls, starttls or none, not {other:?}"),
        };
        let port = match env::var("SMTP_PORT") {
            Ok(port) => port.parse()?,
            Err(_) => default_port,
        };
        let mut builder = builder.port(port);
        if let (Ok(username), Ok(password)) = (env::var("SMTP_USERNAME"), env::var("SMTP_PASSWORD")) {
            builder = builder.credentials(Credentials::new(username, password));
        }

        let from = env::var("MAIL_FROM").map_err(|_| anyhow::anyhow!("MAIL_FROM not set"))?;
        tracing::info!(host, port, tls, "sending email over SMTP");
        Ok(Self { transport: builder.build(), from: from.parse()? })
    }

    /// Whether the SMTP server answers (and takes our login): a NOOP on a
    /// connection of its own, sending nothing (`/isalive`).
    pub async fn check(&self) -> Result<(), String> {
        match self.transport.test_connection().await {
            Ok(true) => Ok(()),
            Ok(false) => Err("the SMTP server didn't answer NOOP".into()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Sends an email in the background: a slow or failing SMTP
    /// server never holds up the request that asked for it. Failures go to
    /// the log.
    pub fn send(self: &Arc<Self>, to: &str, subject: &str, body: String) {
        self.send_message(self.message(to, None, subject, body));
    }

    /// `send`, with replies going to `reply_to` rather than to MAIL_FROM.
    pub fn send_with_reply_to(self: &Arc<Self>, to: &str, reply_to: &str, subject: &str, body: String) {
        self.send_message(self.message(to, Some(reply_to), subject, body));
    }

    /// Sends an email people signed up to and can leave (the inbox
    /// emails), waiting for the SMTP server to take it, so a job sending
    /// many goes one at a time. `unsubscribe` is the address that turns
    /// them off when posted to: in `List-Unsubscribe`, with
    /// `List-Unsubscribe-Post` so mail apps' own button does it in one
    /// click (RFC 8058, which Gmail and Yahoo want of bulk senders).
    pub async fn send_unsubscribable(
        &self,
        to: &str,
        subject: &str,
        body: String,
        unsubscribe: &str,
    ) -> anyhow::Result<()> {
        let message = self
            .builder(to, None)?
            .raw_header(HeaderValue::new(
                HeaderName::new_from_ascii_str("List-Unsubscribe"),
                format!("<{unsubscribe}>"),
            ))
            .raw_header(HeaderValue::new(
                HeaderName::new_from_ascii_str("List-Unsubscribe-Post"),
                "List-Unsubscribe=One-Click".to_owned(),
            ));
        let message = Self::finish(message, subject, body)?;
        self.transport.send(message).await?;
        Ok(())
    }

    fn send_message(self: &Arc<Self>, message: anyhow::Result<Message>) {
        let message = match message {
            Ok(message) => message,
            Err(err) => {
                tracing::warn!("couldn't build an email to send: {err}");
                return;
            }
        };
        let mailer = self.clone();
        tokio::spawn(async move {
            match mailer.transport.send(message).await {
                Ok(_) => tracing::info!("email accepted by the SMTP server"),
                Err(err) => tracing::error!("sending email failed: {err}"),
            }
        });
    }

    fn message(&self, to: &str, reply_to: Option<&str>, subject: &str, body: String) -> anyhow::Result<Message> {
        Self::finish(self.builder(to, reply_to)?, subject, body)
    }

    fn builder(&self, to: &str, reply_to: Option<&str>) -> anyhow::Result<MessageBuilder> {
        let mut builder = Message::builder().from(self.from.clone()).to(to.parse()?);
        if let Some(reply_to) = reply_to {
            builder = builder.reply_to(reply_to.parse()?);
        }
        Ok(builder)
    }

    /// The subject and both halves of the body, plain and HTML.
    fn finish(builder: MessageBuilder, subject: &str, body: String) -> anyhow::Result<Message> {
        let html = html(&body);
        Ok(builder.subject(subject).multipart(MultiPart::alternative_plain_html(body, html))?)
    }
}

/// The HTML half of each email, made from its plain text: escaped, blank
/// lines as paragraphs, web addresses as links. Spam filters mark down
/// text-only mail, and this way each email is written once.
fn html(text: &str) -> String {
    let paragraphs: String = text
        .replace("\r\n", "\n")
        .split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
        .map(|paragraph| {
            let lines: Vec<String> = paragraph.lines().map(linkify).collect();
            format!("<p>{}</p>\n", lines.join("<br>\n"))
        })
        .collect();
    format!(
        "<!doctype html>\n\
         <html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"></head>\n\
         <body style=\"margin:0;padding:24px 16px;color:#1b1c1f;font:16px/1.5 -apple-system,\
         'Segoe UI',Roboto,Helvetica,Arial,sans-serif\">\n\
         <div style=\"max-width:560px;margin:0 auto;overflow-wrap:anywhere\">\n\
         {paragraphs}</div>\n</body></html>\n"
    )
}

/// One line, escaped, with each http(s) address made a link.
fn linkify(line: &str) -> String {
    line.split(' ')
        .map(|word| {
            let escaped = html_escape(word);
            if word.starts_with("https://") || word.starts_with("http://") {
                format!("<a href=\"{escaped}\" style=\"color:#2563eb\">{escaped}</a>")
            } else {
                escaped
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::html;

    #[test]
    fn html_has_paragraphs_and_links() {
        let html = html("Hi,\n\nOpen this link:\n\nhttps://sandhouse.app/verify?token=a&b=c\n\nSandHouse\n");
        assert!(html.contains("<p>Hi,</p>"));
        assert!(html.contains(
            "<a href=\"https://sandhouse.app/verify?token=a&amp;b=c\" style=\"color:#2563eb\">\
             https://sandhouse.app/verify?token=a&amp;b=c</a>"
        ));
        assert!(html.contains("<p>SandHouse</p>"));
    }

    #[test]
    fn html_escapes_what_people_write() {
        let html = html("From: a@b.c\nSent.\n\n<script>alert('x')</script> & \"javascript:x\"");
        assert!(html.contains("<p>From: a@b.c<br>\nSent.</p>"));
        assert!(html.contains("&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;javascript:x&quot;"));
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<a "));
    }
}
