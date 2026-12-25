use uuid::Uuid;

/// A new session id. The `code_` prefix marks sessions that started in eay-code.
pub fn new_session_id() -> String {
    format!("code_{}", &Uuid::new_v4().simple().to_string()[..10])
}
