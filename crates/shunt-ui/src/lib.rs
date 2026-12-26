#![forbid(unsafe_code)]

//! Linear-style UI state model, Command Palette (`Ctrl+K`), and Unified Streaming Hub catalog.

pub mod launcher;

use shunt_core::{AspectMode, ConnectionState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingService {
    YouTube,
    Netflix,
    PrimeVideo,
    DisneyPlus,
}

impl StreamingService {
    pub const ALL: [Self; 4] = [
        Self::YouTube,
        Self::Netflix,
        Self::PrimeVideo,
        Self::DisneyPlus,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube",
            Self::Netflix => "Netflix",
            Self::PrimeVideo => "Amazon Prime Video",
            Self::DisneyPlus => "Disney+",
        }
    }

    /// Official web app URL launched via Edge `--app=<url>` for legal PlayReady HD/4K DRM playback.
    pub fn official_url(self) -> &'static str {
        match self {
            Self::YouTube => "https://www.youtube.com",
            Self::Netflix => "https://www.netflix.com",
            Self::PrimeVideo => "https://www.primevideo.com",
            Self::DisneyPlus => "https://www.disneyplus.com",
        }
    }

    /// Returns whether the service typically blocks Android screen mirroring via Widevine/FLAG_SECURE.
    pub fn requires_drm_hub(self) -> bool {
        !matches!(self, Self::YouTube)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandItem {
    pub id: String,
    pub label: String,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct UiState {
    pub connection: ConnectionState,
    pub command_palette_open: bool,
    pub command_query: String,
    pub telemetry_drawer_open: bool,
    pub pip_mode: bool,
    pub fullscreen: bool,
    pub muted: bool,
    pub aspect_mode: AspectMode,
    pub top_pill_visible: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Disconnected,
            command_palette_open: false,
            command_query: String::new(),
            telemetry_drawer_open: false,
            pip_mode: false,
            fullscreen: false,
            muted: false,
            aspect_mode: AspectMode::Fit,
            top_pill_visible: false,
        }
    }
}

impl UiState {
    pub fn default_commands() -> Vec<CommandItem> {
        let mut items = vec![
            CommandItem {
                id: "window.fullscreen".into(),
                label: "Alternar pantalla completa".into(),
                category: "Ventana",
                shortcut: Some("F11"),
            },
            CommandItem {
                id: "window.pip".into(),
                label: "Alternar modo Mini / PiP".into(),
                category: "Ventana",
                shortcut: Some("Ctrl+Shift+P"),
            },
            CommandItem {
                id: "window.fit_fill".into(),
                label: "Alternar modo Fit / Fill".into(),
                category: "Vista",
                shortcut: Some("Ctrl+M"),
            },
            CommandItem {
                id: "window.auto_fit".into(),
                label: "Auto-ajustar ventana sin bordes".into(),
                category: "Vista",
                shortcut: Some("Ctrl+A"),
            },
            CommandItem {
                id: "window.topmost".into(),
                label: "Fijar encima (Always-on-Top)".into(),
                category: "Ventana",
                shortcut: Some("Ctrl+O"),
            },
            CommandItem {
                id: "view.telemetry".into(),
                label: "Mostrar / ocultar telemetría".into(),
                category: "Vista",
                shortcut: Some("Ctrl+I"),
            },
            CommandItem {
                id: "audio.mute".into(),
                label: "Silenciar / reactivar audio".into(),
                category: "Audio",
                shortcut: Some("Ctrl+U"),
            },
            CommandItem {
                id: "device.screen_power".into(),
                label: "Apagar / encender pantalla física".into(),
                category: "Control",
                shortcut: Some("Ctrl+S"),
            },
            CommandItem {
                id: "nav.recents".into(),
                label: "Apps recientes".into(),
                category: "Control",
                shortcut: Some("Ctrl+R"),
            },
            CommandItem {
                id: "capture.screenshot".into(),
                label: "Capturar pantalla (PNG)".into(),
                category: "Acciones",
                shortcut: Some("Ctrl+Shift+S"),
            },
        ];

        for service in StreamingService::ALL {
            items.push(CommandItem {
                id: format!("hub.{}", service.name().to_lowercase().replace(' ', "_")),
                label: format!("Abrir {} (Streaming Hub)", service.name()),
                category: "Streaming Hub",
                shortcut: None,
            });
        }

        items
    }

    pub fn filter_commands<'a>(commands: &'a [CommandItem], query: &str) -> Vec<&'a CommandItem> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return commands.iter().collect();
        }
        commands
            .iter()
            .filter(|cmd| {
                cmd.label.to_lowercase().contains(&q)
                    || cmd.category.to_lowercase().contains(&q)
                    || cmd.id.to_lowercase().contains(&q)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_palette_finds_drm_streaming_hub_entries() {
        let commands = UiState::default_commands();
        let results = UiState::filter_commands(&commands, "netflix");
        assert_eq!(results.len(), 1);
        assert!(results[0].label.contains("Netflix"));
        assert!(StreamingService::Netflix.requires_drm_hub());
        assert!(!StreamingService::YouTube.requires_drm_hub());
    }
}
