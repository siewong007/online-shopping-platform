use std::time::Duration;

use anyhow::{Context, Result, bail};
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    message::{Mailbox, Message},
    transport::smtp::authentication::Credentials,
};
use sqlx::PgPool;

use crate::{db, modules::audit};

const OUTBOX_POLL_INTERVAL: Duration = Duration::from_secs(30);
const COMPANY_NAME: &str = "Ekoway Hardware";

/// Transactional email over the operator's SMTP relay. Disabled unless both `SMTP_HOST` and
/// `SMTP_FROM_ADDRESS` are configured, so local dev and tests never open network connections.
/// A misconfigured value stops startup (like `PAYMENT_ACTIVATION_MODE`) instead of silently
/// dropping customer emails in production.
#[derive(Clone)]
pub struct Emailer {
    enabled: bool,
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    from: String,
}

impl Emailer {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 587,
            username: None,
            password: None,
            from: String::new(),
        }
    }

    pub fn from_environment() -> Result<Self> {
        let host = std::env::var("SMTP_HOST")
            .unwrap_or_default()
            .trim()
            .to_string();
        let from = std::env::var("SMTP_FROM_ADDRESS")
            .unwrap_or_default()
            .trim()
            .to_string();

        if host.is_empty() && from.is_empty() {
            return Ok(Self::disabled());
        }
        if host.is_empty() || from.is_empty() {
            bail!(
                "Transactional email requires both SMTP_HOST and SMTP_FROM_ADDRESS when either is set"
            );
        }
        parse_mailbox(&from)
            .context("SMTP_FROM_ADDRESS must look like \"Name <address>\" or \"address\"")?;

        let port = match std::env::var("SMTP_PORT") {
            Ok(raw) => raw
                .trim()
                .parse::<u16>()
                .context("SMTP_PORT must be a TCP port number")?,
            Err(_) => 587,
        };

        let username = std::env::var("SMTP_USERNAME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let password = std::env::var("SMTP_PASSWORD").ok();

        Ok(Self {
            enabled: true,
            host,
            port,
            username,
            password,
            from,
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Durable send path: a single awaited INSERT into `email_outbox`, so the caller stays
    /// non-blocking and an SMTP blip can never lose the message — the outbox worker retries.
    /// It must never block or fail the business mutation that triggered it.
    async fn enqueue(&self, pool: &PgPool, recipient: &str, subject: String, body: String) {
        if !self.enabled || recipient.trim().is_empty() {
            return;
        }
        if let Err(error) = db::enqueue_email(pool, recipient, &subject, &body).await {
            tracing::warn!(%error, to = %mask_email(recipient), subject = %subject, "failed to queue transactional email");
        }
    }

    /// Background delivery loop over `email_outbox`. Spawned once at startup; every 30 seconds
    /// it claims due rows and sends each through the SMTP relay. Failures back off
    /// exponentially in the database and surface as warnings plus an audit event once the row
    /// exhausts its attempts.
    pub fn spawn_outbox_worker(
        &self,
        pool: PgPool,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        if !self.enabled {
            return None;
        }
        let emailer = self.clone();
        Some(tokio::spawn(async move {
            let mut ticker = tokio::time::interval(OUTBOX_POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if let Err(error) = emailer.process_outbox_batch(&pool).await {
                            tracing::warn!(%error, "email outbox pass failed");
                        }
                    }
                    changed = shutdown.changed() => {
                        if changed.is_err() || *shutdown.borrow() {
                            tracing::info!("email outbox worker stopping for shutdown");
                            break;
                        }
                    }
                }
            }
        }))
    }

    async fn process_outbox_batch(&self, pool: &PgPool) -> Result<()> {
        if let Err(error) = db::prune_old_outbox_emails(pool).await {
            tracing::warn!(%error, "email outbox cleanup failed");
        }

        let due_emails = db::claim_due_emails(pool).await?;
        if due_emails.is_empty() {
            return Ok(());
        }

        let transport = self.build_transport();
        let from = parse_mailbox(&self.from);

        for email in due_emails {
            let masked_to = mask_email(&email.recipient);
            let delivery_result = match (&from, &transport) {
                (Ok(from_mailbox), Ok(smtp_transport)) => {
                    self.deliver_once(
                        smtp_transport,
                        from_mailbox,
                        &email.recipient,
                        &email.subject,
                        &email.body,
                    )
                    .await
                }
                (Err(error), _) => Err(anyhow::anyhow!("{error:#}")),
                (_, Err(error)) => Err(anyhow::anyhow!("{error:#}")),
            };
            match delivery_result {
                Ok(()) => {
                    if let Err(error) = db::mark_email_sent(pool, email.id).await {
                        tracing::warn!(id = email.id, %error, "failed to mark outbox email as sent");
                        continue;
                    }
                }
                Err(error) => {
                    let error_summary = format!("{error:#}");
                    tracing::warn!(
                        id = email.id,
                        to = %masked_to,
                        subject = %email.subject,
                        error = %error_summary,
                        "transactional email delivery failed"
                    );
                    match db::mark_email_failed(pool, email.id, &error_summary).await {
                        Ok(status) if status == "failed" => {
                            audit::service::record_event(
                                pool,
                                "system",
                                "email_failed",
                                "email_outbox",
                                &email.id.to_string(),
                                &email.subject,
                            )
                            .await;
                        }
                        Ok(_) => {}
                        Err(db_err) => {
                            tracing::warn!(id = email.id, %db_err, "failed to record outbox delivery failure");
                            continue;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn enqueue_order_confirmation(&self, pool: &PgPool, order: &crate::models::Order) {
        let subject = format!("{} order #{} received", COMPANY_NAME, order.id);
        let contact_line = if order.customer_phone.trim().is_empty() {
            "We will contact you when your order is ready.".to_string()
        } else {
            format!(
                "We will contact you at {} when your order is ready.",
                order.customer_phone.trim()
            )
        };
        let body = format!(
            "Hi {},\n\nThank you for your order #{} placed on {}.\n\n{}\n\nTotal: {}\n\n{}\n\n{}\n",
            order.customer_name,
            order.id,
            order.created_at,
            format_order_lines(order),
            format_cents(i64::from(order.total_cents)),
            contact_line,
            COMPANY_NAME,
        );
        self.enqueue(pool, &order.customer_email, subject, body)
            .await;
    }

    pub async fn enqueue_payment_captured(&self, pool: &PgPool, order_id: i32) {
        if !self.enabled {
            return;
        }
        let Some(contact) = fetch_order_contact(pool, order_id).await else {
            tracing::warn!(order_id, "captured payment email skipped: order not found");
            return;
        };
        let subject = format!(
            "{} payment received for order #{}",
            COMPANY_NAME, contact.order_id
        );
        let body = format!(
            "Hi {},\n\nWe have received your payment of {} for order #{}. Thank you.\n\n{}\n",
            contact.customer_name,
            format_cents(i64::from(contact.total_cents)),
            contact.order_id,
            COMPANY_NAME,
        );
        self.enqueue(pool, &contact.customer_email, subject, body)
            .await;
    }

    pub async fn enqueue_refund_notice(&self, pool: &PgPool, order_id: i32, amount_cents: i32) {
        if !self.enabled {
            return;
        }
        let Some(contact) = fetch_order_contact(pool, order_id).await else {
            tracing::warn!(order_id, "refund email skipped: order not found");
            return;
        };
        let subject = format!(
            "{} refund processed for order #{}",
            COMPANY_NAME, contact.order_id
        );
        let body = format!(
            "Hi {},\n\nA refund of {} for order #{} has been processed. It may take a few business days to appear on your statement.\n\n{}\n",
            contact.customer_name,
            format_cents(i64::from(amount_cents)),
            contact.order_id,
            COMPANY_NAME,
        );
        self.enqueue(pool, &contact.customer_email, subject, body)
            .await;
    }

    pub async fn enqueue_password_reset(
        &self,
        pool: &PgPool,
        recipient: &str,
        display_name: &str,
        reset_url: &str,
    ) {
        if !self.enabled {
            return;
        }
        let subject = format!("Reset your {COMPANY_NAME} password");
        let greeting = if display_name.trim().is_empty() {
            "Hi".to_string()
        } else {
            format!("Hi {}", display_name.trim())
        };
        let body = format!(
            "{greeting},\n\nWe received a request to reset the password for your {COMPANY_NAME} account.\n\nUse this link within 1 hour to choose a new password:\n{reset_url}\n\nIf you did not request this, you can safely ignore this email.\n\n{COMPANY_NAME}\n"
        );
        self.enqueue(pool, recipient, subject, body).await;
    }

    fn build_transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
        let mut builder = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.host)
            .context("SMTP relay hostname is invalid")?
            .port(self.port)
            .timeout(Some(Duration::from_secs(10)));
        if let Some(username) = &self.username {
            builder = builder.credentials(Credentials::new(
                username.clone(),
                self.password.clone().unwrap_or_default(),
            ));
        }
        Ok(builder.build())
    }

    async fn deliver_once(
        &self,
        transport: &AsyncSmtpTransport<Tokio1Executor>,
        from: &Mailbox,
        to: &str,
        subject: &str,
        body: &str,
    ) -> Result<()> {
        let address = to
            .trim()
            .parse::<lettre::Address>()
            .map_err(|_| anyhow::anyhow!("recipient email address is invalid"))?;
        let recipient = Mailbox::new(None, address);
        let message = Message::builder()
            .from(from.clone())
            .to(recipient)
            .subject(subject)
            .body(body.to_string())
            .context("transactional email could not be encoded")?;

        match tokio::time::timeout(Duration::from_secs(20), transport.send(message)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(anyhow::anyhow!("SMTP send failed: {error}")),
            Err(_) => Err(anyhow::anyhow!("SMTP send timed out after 20s")),
        }
    }
}

struct OrderEmailContact {
    order_id: i32,
    customer_name: String,
    customer_email: String,
    total_cents: i32,
}

async fn fetch_order_contact(pool: &PgPool, order_id: i32) -> Option<OrderEmailContact> {
    let result = sqlx::query_as::<_, (i32, String, String, i32)>(
        r#"
        SELECT orders.id,
               orders.customer_name,
               orders.customer_email,
               COALESCE(meta.total_cents, orders.subtotal_cents)
        FROM orders
        LEFT JOIN order_sales_meta meta ON meta.order_id = orders.id
        WHERE orders.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_optional(pool)
    .await;

    match result {
        Ok(Some((order_id, customer_name, customer_email, total_cents))) => {
            Some(OrderEmailContact {
                order_id,
                customer_name,
                customer_email,
                total_cents,
            })
        }
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(%error, order_id, "failed to load order contact for email");
            None
        }
    }
}

fn parse_mailbox(value: &str) -> Result<Mailbox> {
    value
        .parse::<Mailbox>()
        .with_context(|| format!("\"{value}\" is not a valid email address"))
}

fn mask_email(value: &str) -> String {
    let trimmed = value.trim();
    match trimmed.split_once('@') {
        Some((local, domain)) => {
            let prefix: String = local.chars().take(2).collect();
            format!("{prefix}***@{domain}")
        }
        None => "***".to_string(),
    }
}

fn format_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}RM {}.{:02}", abs / 100, abs % 100)
}

fn format_order_lines(order: &crate::models::Order) -> String {
    order
        .items
        .iter()
        .map(|item| {
            format!(
                "- {} x{} ({})",
                item.product_name,
                item.quantity,
                format_cents(i64::from(item.unit_price_cents) * i64::from(item.quantity))
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One sequential test: the three scenarios share process-global SMTP_* env vars, and
    /// sibling tests would race on them.
    #[test]
    fn configuration_gates_are_exact() {
        // Nothing configured -> disabled (dev/test default).
        unsafe {
            std::env::remove_var("SMTP_HOST");
        }
        unsafe {
            std::env::remove_var("SMTP_FROM_ADDRESS");
        }
        assert!(!Emailer::from_environment().expect("default").is_enabled());

        // Half-configured -> rejected rather than half-enabled.
        unsafe {
            std::env::set_var("SMTP_HOST", "relay.example.com");
        }
        unsafe {
            std::env::remove_var("SMTP_FROM_ADDRESS");
        }
        assert!(Emailer::from_environment().is_err());
        unsafe {
            std::env::remove_var("SMTP_HOST");
        }
        unsafe {
            std::env::set_var("SMTP_FROM_ADDRESS", "orders@ekowayhardware.com");
        }
        assert!(Emailer::from_environment().is_err());

        // Fully configured -> enabled; an unparseable From address still stops startup.
        unsafe {
            std::env::set_var("SMTP_HOST", "relay.example.com");
        }
        unsafe {
            std::env::set_var("SMTP_PORT", "2525");
        }
        unsafe {
            std::env::set_var(
                "SMTP_FROM_ADDRESS",
                "Ekoway Hardware <orders@ekowayhardware.com>",
            );
        }
        let emailer = Emailer::from_environment().expect("valid configuration");
        assert!(emailer.is_enabled());
        unsafe {
            std::env::set_var("SMTP_USERNAME", "   ");
        }
        let emailer_blank_user = Emailer::from_environment().expect("blank username allowed");
        assert!(emailer_blank_user.is_enabled());
        assert!(emailer_blank_user.username.is_none());
        unsafe {
            std::env::set_var("SMTP_FROM_ADDRESS", "not-an-address");
        }
        assert!(Emailer::from_environment().is_err());
        unsafe {
            std::env::remove_var("SMTP_HOST");
        }
        unsafe {
            std::env::remove_var("SMTP_PORT");
        }
        unsafe {
            std::env::remove_var("SMTP_USERNAME");
        }
        unsafe {
            std::env::remove_var("SMTP_FROM_ADDRESS");
        }
    }

    #[test]
    fn money_and_lines_render_customer_friendly_text() {
        assert_eq!(format_cents(1234), "RM 12.34");
        assert_eq!(format_cents(5), "RM 0.05");

        let order = crate::models::Order {
            id: 7,
            customer_name: "Ali".to_string(),
            customer_email: "ali@example.com".to_string(),
            customer_phone: "012-345".to_string(),
            subtotal_cents: 300,
            discount_cents: 0,
            tax_cents: 0,
            shipping_cents: 0,
            total_cents: 300,
            fulfillment_status: "received".to_string(),
            fulfillment_method: "pickup".to_string(),
            channel: "web".to_string(),
            created_at: "2026-08-22 10:00:00+00".to_string(),
            items: vec![],
            fulfillment_history: vec![],
            applied_offers: vec![],
        };
        assert_eq!(format_order_lines(&order), "");
    }
}
