use super::SystemEvent;

pub fn watch(_on_event: impl Fn(SystemEvent) + Clone + Send + 'static) -> bool {
    true
}

pub struct Notifier;

impl Notifier {
    pub fn post(&self, title: &str, body: &str) {
        eprintln!("fivebarsd: notification: {title}: {body}");
    }
}
