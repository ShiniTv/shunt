//! Unified Streaming Hub launcher for legal HD/4K PlayReady DRM playback via Edge `--app=`.

use std::path::PathBuf;
use std::process::Command;

use crate::StreamingService;

/// Launches an official streaming service in a minimalist, chromeless Microsoft Edge app window.
pub fn launch_streaming_service(service: StreamingService) -> Result<(), String> {
    let edge = find_edge_executable()
        .ok_or_else(|| "No se encontró Microsoft Edge (msedge.exe) en el sistema.".to_string())?;

    let app_arg = format!("--app={}", service.official_url());
    Command::new(edge)
        .arg(app_arg)
        .spawn()
        .map_err(|e| format!("No se pudo abrir {}: {e}", service.name()))?;

    Ok(())
}

/// Parses a short CLI alias (`youtube`, `netflix`, `prime`, `disney`) into a `StreamingService`.
pub fn parse_service_alias(name: &str) -> Option<StreamingService> {
    match name.trim().to_lowercase().as_str() {
        "youtube" | "yt" => Some(StreamingService::YouTube),
        "netflix" | "nf" => Some(StreamingService::Netflix),
        "prime" | "primevideo" | "amazon" => Some(StreamingService::PrimeVideo),
        "disney" | "disneyplus" | "disney+" => Some(StreamingService::DisneyPlus),
        _ => None,
    }
}

fn find_edge_executable() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_streaming_service_aliases() {
        assert_eq!(parse_service_alias("netflix"), Some(StreamingService::Netflix));
        assert_eq!(parse_service_alias("Prime"), Some(StreamingService::PrimeVideo));
        assert_eq!(parse_service_alias("yt"), Some(StreamingService::YouTube));
        assert_eq!(parse_service_alias("disney+"), Some(StreamingService::DisneyPlus));
        assert_eq!(parse_service_alias("unknown"), None);
    }
}
