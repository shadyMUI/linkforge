// Every text of the window. Each language has its own file in `lang`.
//
// The language follows the computer, unless the user picks one in Settings.

import { translateError, type Errors } from "./errors";
import { de, deErrors } from "./lang/de";
import { en, type Texts } from "./lang/en";
import { es, esErrors } from "./lang/es";
import { fr, frErrors } from "./lang/fr";
import { it, itErrors } from "./lang/it";

/** Languages with their own name, in the order of the list in Settings. */
export const LANGUAGES = {
  en: "English",
  it: "Italiano",
  de: "Deutsch",
  es: "Español",
  fr: "Français",
} as const;

export type Language = keyof typeof LANGUAGES;

const TEXTS: Record<Language, Texts> = { en, it, de, es, fr };

const ERRORS: Record<Exclude<Language, "en">, Errors> = {
  it: itErrors,
  de: deErrors,
  es: esErrors,
  fr: frErrors,
};

const STORAGE_KEY = "linkforge.language";

function isLanguage(value: unknown): value is Language {
  return typeof value === "string" && Object.hasOwn(LANGUAGES, value);
}

/** The language picked in Settings, or null to follow the computer. */
export function chosenLanguage(): Language | null {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return isLanguage(value) ? value : null;
  } catch {
    return null;
  }
}

/** Keep the choice. The texts are constants, so the window must load again. */
export function rememberLanguage(language: Language | null) {
  if (language) {
    localStorage.setItem(STORAGE_KEY, language);
  } else {
    localStorage.removeItem(STORAGE_KEY);
  }
}

function computerLanguage(): Language {
  for (const tag of navigator.languages ?? [navigator.language]) {
    const primary = tag.toLowerCase().split("-")[0];
    if (isLanguage(primary)) return primary;
  }
  return "en";
}

export const language = chosenLanguage() ?? computerLanguage();

/** Keep the region of the computer, for example de-AT, when it fits. */
export const locale =
  navigator.languages?.find((tag) => tag.toLowerCase().startsWith(language)) ??
  language;

export const t = TEXTS[language];

document.documentElement.lang = language;

/** The message of a failed command, in the user's language when known. */
export function errorText(failure: unknown): string {
  const raw = failure instanceof Error ? failure.message : String(failure);
  return language === "en" ? raw : translateError(raw, ERRORS[language]);
}
