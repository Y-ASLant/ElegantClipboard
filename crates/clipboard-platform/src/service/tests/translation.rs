use super::*;
use crate::{
    TranslationCommand, TranslationEvent, TranslationSource, translation::TranslationError,
};
use clipboard_core::database::SettingsRepository;
use std::{io, net::TcpListener};

#[test]
fn translation_disabled_does_not_send_clipboard_history_or_selection() -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let directory = tempfile::tempdir()?;
    let database = Database::new(directory.path().join("clipboard.db"))?;
    let history = History::new(&database);
    let row = history.capture("private history fixture")?.unwrap();
    let endpoint = format!("http://{}/v1", server.local_addr()?);
    SettingsRepository::new(&database).set_batch(&[
        ("translate_provider", "openai"),
        ("translate_openai_endpoint", &endpoint),
        ("translate_openai_api_key", "fixture-key"),
        ("translate_openai_model", "fixture-model"),
        ("translate_selection_enabled", "true"),
        ("translate_selection_shortcut", "Ctrl+Alt+T"),
        ("translate_proxy_mode", "none"),
    ])?;
    drop(history);
    drop(database);

    let (service, events) = Service::start(Some(directory.path().to_owned()), false)?;
    assert_eq!(service.initial_translation.openai.endpoint, endpoint);
    for (id, source) in [
        (1, TranslationSource::History(row)),
        (2, TranslationSource::Selection((0, 0))),
    ] {
        service.send(Command::Translation(TranslationCommand::Run { id, source }))?;
        wait_for(
            &events,
            Duration::from_secs(3),
            "disabled translation did not respond",
            |event| match event {
                Event::Translation(TranslationEvent::Finished { id: actual, result })
                    if actual == id =>
                {
                    assert!(matches!(result, Err(TranslationError::Disabled)));
                    Some(())
                }
                Event::Translation(TranslationEvent::SourceReady { .. }) => {
                    panic!("published private text while disabled")
                }
                _ => None,
            },
        );
    }
    assert!(matches!(server.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    Ok(())
}
