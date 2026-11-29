use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SupportConversation {
    pub id: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub customer_account_id: Option<i32>,
    pub assigned_admin_user_id: Option<i32>,
    pub assigned_admin_display_name: Option<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_message_at: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SupportMessage {
    pub id: i32,
    pub conversation_id: i32,
    pub author_kind: String,
    pub admin_user_id: Option<i32>,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct SupportIdentity {
    pub conversation_id: i32,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SupportInboxItem {
    pub id: i32,
    pub guest_name: String,
    pub guest_email: String,
    pub customer_account_id: Option<i32>,
    pub assigned_admin_user_id: Option<i32>,
    pub assigned_admin_display_name: Option<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_message_at: String,
    pub last_message_preview: String,
    pub last_message_author_kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSupportConversationInput {
    pub guest_name: String,
    pub guest_email: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSupportMessageInput {
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSupportConversationInput {
    pub status: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SupportMessagesQuery {
    pub after_id: Option<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdminSupportInboxQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
    pub before: Option<i32>,
    #[serde(default)]
    pub before_ts: Option<String>,
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAdminSupportConversationInput {
    pub status: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub assigned_admin_user_id: Option<Option<i32>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateSupportConversationPayload {
    pub token: String,
    pub conversation: SupportConversation,
    pub messages: Vec<SupportMessage>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SupportMessagesPayload {
    pub messages: Vec<SupportMessage>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminSupportThreadPayload {
    pub conversation: SupportConversation,
    pub messages: Vec<SupportMessage>,
}
