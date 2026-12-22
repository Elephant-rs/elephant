use crate::protocol;

/// A notification sent with `NOTIFY` (or `pg_notify`) on a channel this
/// session listens to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    process_id: i32,
    channel: String,
    payload: String,
}

impl Notification {
    /// The process ID of the notifying session's backend.
    pub fn process_id(&self) -> i32 {
        self.process_id
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// The payload, empty when none was given.
    pub fn payload(&self) -> &str {
        &self.payload
    }
}

impl From<protocol::Notification> for Notification {
    fn from(notification: protocol::Notification) -> Self {
        Self {
            process_id: notification.process_id,
            channel: notification.channel,
            payload: notification.payload,
        }
    }
}
