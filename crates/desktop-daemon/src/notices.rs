//! Short texts the mirror window shows when dropped files join the transfer
//! queue.

use video_player::language::Language;

/// Shown after files dropped on the mirror window were added to the queue.
pub(crate) fn queued(
    language: Language,
    queued: usize,
    total: usize,
    failure: Option<&str>,
) -> String {
    let added = if total == 1 {
        match (language, queued) {
            (Language::English, 1) => "1 file added to Transfers",
            (Language::English, _) => "File not added to Transfers",
            (Language::Italian, 1) => "1 file aggiunto ai Trasferimenti",
            (Language::Italian, _) => "File non aggiunto ai Trasferimenti",
            (Language::German, 1) => "1 Datei zu den Übertragungen hinzugefügt",
            (Language::German, _) => "Datei nicht zu den Übertragungen hinzugefügt",
            (Language::Spanish, 1) => "1 archivo añadido a Transferencias",
            (Language::Spanish, _) => "Archivo no añadido a Transferencias",
            (Language::French, 1) => "1 fichier ajouté aux transferts",
            (Language::French, _) => "Fichier non ajouté aux transferts",
        }
        .to_owned()
    } else {
        match language {
            Language::English => format!("{queued} of {total} files added to Transfers"),
            Language::Italian => format!("{queued} file su {total} aggiunti ai Trasferimenti"),
            Language::German => {
                format!("{queued} von {total} Dateien zu den Übertragungen hinzugefügt")
            }
            Language::Spanish => {
                format!("{queued} de {total} archivos añadidos a Transferencias")
            }
            Language::French => format!("{queued} fichiers sur {total} ajoutés aux transferts"),
        }
    };
    match failure {
        Some(reason) => format!("{added}. {}", reason_text(language, reason)),
        None => added,
    }
}

/// The phone answers in English. Translate the one reason the user can act on
/// and keep any other as it is.
fn reason_text(language: Language, reason: &str) -> &str {
    if !reason.starts_with("Allow all files") {
        return reason;
    }
    match language {
        Language::English => reason,
        Language::Italian => "Consenti “File” in LinkForge sul telefono.",
        Language::German => "Erlaube „Dateien“ in LinkForge auf dem Telefon.",
        Language::Spanish => "Permite «Archivos» en LinkForge, en el teléfono.",
        Language::French => "Autorisez « Fichiers » dans LinkForge sur le téléphone.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_permission_is_explained_in_the_chosen_language() {
        let text = queued(
            Language::German,
            1,
            3,
            Some("Allow all files access for LinkForge"),
        );
        assert_eq!(
            text,
            "1 von 3 Dateien zu den Übertragungen hinzugefügt. Erlaube „Dateien“ in LinkForge auf dem Telefon."
        );
    }

    #[test]
    fn an_unknown_reason_stays_as_it_is() {
        let text = queued(Language::Italian, 0, 1, Some("no space left"));
        assert_eq!(text, "File non aggiunto ai Trasferimenti. no space left");
    }
}
