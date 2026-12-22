//! Only these glyphs get embedded (compile-time subset of the Phosphor TTFs).
egui_phosphor::subset! {
    pub mod ph {
        use regular::{
            APP_WINDOW, ARROW_U_UP_LEFT, ARROW_U_UP_RIGHT, CARET_DOWN, CLOSED_CAPTIONING, CROP, CURSOR_CLICK,
            DOTS_SIX_VERTICAL, EXPORT, FILM_STRIP, FOLDER_OPEN, GEAR, MAGNIFYING_GLASS_MINUS, MAGNIFYING_GLASS_PLUS,
            MAGIC_WAND, MICROPHONE, MICROPHONE_SLASH, MINUS, MONITOR, MUSIC_NOTES, PLUS, SCISSORS, SELECTION,
            SPEAKER_HIGH, SPEAKER_SLASH, SPARKLE, TEXT_T, TRASH, WEBCAM, WEBCAM_SLASH, X
        };
        use fill::{PAUSE, PLAY, RECORD, SKIP_BACK, SKIP_FORWARD, STOP};
    }
}
pub use ph::{fill, regular};
