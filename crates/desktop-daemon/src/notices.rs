//! Short texts the mirror window shows while files are copied to the phone.

use video_player::language::Language;

/// Shown while file number `index` of `total` is on its way.
pub(crate) fn copying(language: Language, index: usize, total: usize) -> String {
    match language {
        Language::English => format!("Copying file {index} of {total}"),
        Language::Italian => format!("Copio il file {index} di {total}"),
        Language::German => format!("Datei {index} von {total} wird kopiert"),
        Language::Spanish => format!("Copiando el archivo {index} de {total}"),
        Language::French => format!("Copie du fichier {index} sur {total}"),
    }
}

/// Shown when the last file is done or the copy stopped.
pub(crate) fn summary(
    language: Language,
    copied: usize,
    total: usize,
    failure: Option<&str>,
) -> String {
    if let Some(reason) = failure {
        let reason = reason_text(language, reason);
        return match language {
            Language::English => format!("{copied} of {total} copied. {reason}"),
            Language::Italian => format!("Copiati {copied} di {total}. {reason}"),
            Language::German => format!("{copied} von {total} kopiert. {reason}"),
            Language::Spanish => format!("Copiados {copied} de {total}. {reason}"),
            Language::French => format!("{copied} sur {total} copiés. {reason}"),
        };
    }
    match language {
        Language::English => format!("{copied} of {total} copied to Download on the phone"),
        Language::Italian => format!("Copiati {copied} di {total} in Download sul telefono"),
        Language::German => format!("{copied} von {total} nach Download auf dem Telefon kopiert"),
        Language::Spanish => format!("Copiados {copied} de {total} en Download del teléfono"),
        Language::French => format!("{copied} sur {total} copiés dans Download sur le téléphone"),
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
        let text = summary(
            Language::German,
            1,
            3,
            Some("Allow all files access for LinkForge"),
        );
        assert_eq!(
            text,
            "1 von 3 kopiert. Erlaube „Dateien“ in LinkForge auf dem Telefon."
        );
    }

    #[test]
    fn an_unknown_reason_stays_as_it_is() {
        let text = summary(Language::Italian, 0, 1, Some("no space left"));
        assert_eq!(text, "Copiati 0 di 1. no space left");
    }
}
