use tauri::{command, AppHandle, Manager};

use crate::config::{self, AppConfig};
use crate::errors::AppError;
use crate::CurrentRecordingTriggerMode;

fn sync_recording_trigger_mode(app: &AppHandle, config: &AppConfig) {
    if let Ok(mut guard) = app
        .state::<CurrentRecordingTriggerMode>()
        .inner()
        .lock()
    {
        *guard = config.recording_trigger_mode;
    }
}

#[command]
pub async fn get_config() -> Result<AppConfig, AppError> {
    config::load()
}

#[command]
pub async fn save_config(app: AppHandle, config: AppConfig) -> Result<(), AppError> {
    config::save(&config)?;
    sync_recording_trigger_mode(&app, &config);
    Ok(())
}

#[command]
pub async fn update_config_field(
    app: AppHandle,
    field: String,
    value: String,
) -> Result<AppConfig, AppError> {
    let config = config::update_field(&field, &value)?;
    sync_recording_trigger_mode(&app, &config);
    Ok(config)
}
