use crate::translation::{TranslatedText, TranslationConfig, TranslationError};

pub enum TranslationSource {
    History(i64),
    Selection((isize, u32)),
    Text(String),
    Test,
}

pub enum TranslationCommand {
    Configure(Box<TranslationConfig>),
    Run { id: u64, source: TranslationSource },
    Copy { text: String, translated: bool },
}

pub enum TranslationEvent {
    Configured(Result<Box<TranslationConfig>, String>),
    SourceReady {
        id: u64,
        text: String,
    },
    Finished {
        id: u64,
        result: Result<Option<TranslatedText>, TranslationError>,
    },
    Copied(Result<(), String>),
}
