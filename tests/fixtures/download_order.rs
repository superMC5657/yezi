#[derive(serde::Deserialize)]
pub struct Step {
    pub app: String,
    pub attempt: u64,
    pub op: String,
    pub state: Option<yezi_core::models::DownloadState>,
}
pub fn steps() -> Vec<Step> {
    serde_json::from_str(include_str!("download_order.json")).unwrap()
}
impl Step {
    pub fn frame(&self, attempt: u64) -> yezi_core::models::DownloadProgressPayload {
        use yezi_core::models::DownloadState;
        yezi_core::models::DownloadProgressPayload {
            task_id: self.app.clone(),
            attempt_id: Some(attempt),
            file_name: Some("tool.zip".into()),
            downloaded_bytes: 8,
            total_bytes: 8,
            speed_bytes_per_sec: 0,
            state: self.state.unwrap_or_else(|| {
                if self.op == "ok" {
                    DownloadState::Verified
                } else {
                    DownloadState::Tampered
                }
            }),
            message: Some("digest differs".into()),
        }
    }
}
