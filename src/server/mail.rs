//! Outgoing email over SMTP: Resend in prod, Mailpit in dev (see
//! build/dev/docker-compose.yml), or nothing, in which case callers log what
//! they would have sent.

use std::{env, sync::Arc};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, header::ContentType},
    transport::smtp::authentication::Credentials,
};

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

    /// Sends a plain-text email in the background: a slow or failing SMTP
    /// server never holds up the request that asked for it. Failures go to
    /// the log.
    pub fn send(self: &Arc<Self>, to: &str, subject: &str, body: String) {
        self.send_message(self.message(to, None, subject, body));
    }

    /// `send`, with replies going to `reply_to` rather than to MAIL_FROM.
    pub fn send_with_reply_to(self: &Arc<Self>, to: &str, reply_to: &str, subject: &str, body: String) {
        self.send_message(self.message(to, Some(reply_to), subject, body));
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
        let mut builder = Message::builder().from(self.from.clone()).to(to.parse()?);
        if let Some(reply_to) = reply_to {
            builder = builder.reply_to(reply_to.parse()?);
        }
        Ok(builder
            .subject(subject)
            .header(ContentType::TEXT_PLAIN)
            .body(body)?)
    }
}
