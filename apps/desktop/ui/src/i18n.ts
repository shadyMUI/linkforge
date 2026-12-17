// Every text of the window. Each language has its own file in `lang`.
//
// The language follows the computer, unless the user picks one in Settings.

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

// The service and the phone answer in English. These are the messages a person
// can act on; any other one is shown as it is.
const PATTERNS = {
  noPhone: /^No phone is connected/,
  alreadyConnected: /^A phone is already connected/,
  noAnswer: /^The phone did not answer/,
  timeout: /timed? ?out|no reply within/i,
  notANumber: /^This is not a phone number/,
  allowCalls: /^Allow phone calls/,
  allowContacts: /^Allow contacts/,
  allowSms: /^Allow SMS/,
  allowFiles: /^Allow all files/,
  allowPhotoDelete: /^Allow all files access on the phone to delete photos/,
  remoteOff: /^Turn on LinkForge remote control/,
  notificationsOff: /^Turn on notification access/,
  appGone: /^This app is no longer/,
  noCall: /^The phone has no call/,
  cannotDo: /^The phone could not do that/,
  noSignal: /^The phone has no mobile signal/,
  airplane: /^The phone is in airplane mode/,
  smsFailed: /^The phone could not send the message/,
  smsUnconfirmed: /^The phone has not confirmed/,
  noNumber: /^This conversation has no phone number/,
  captureDenied: /^Screen capture was not allowed/,
  proNeeded: /^App windows need Pro Mode/,
  captureFailed: /^Android did not start screen/,
  displayRefused: /^the phone refused the display/,
  noThumbnail: /^The phone has no thumbnail/,
  photoTooLarge: /^This photo is too large/,
  transferStopped: /^The phone stopped sending/,
  uploadInterrupted: /^The upload was interrupted/,
  nameTaken: /^A file with this name/,
  cannotRename: /^Cannot rename/,
  cannotDelete: /^Cannot delete/,
  cannotSave: /^Cannot (save|write)/,
  cannotRead: /^Cannot read/,
  folderNotEmpty: /^This folder is not empty/,
  itemGone: /^This (file|folder) is not available/,
  nameMissing: /^Type a new name/,
  nameHasFolder: /^Use a name without a folder/,
};

export type Errors = Record<keyof typeof PATTERNS, string>;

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
  if (language === "en") return raw;
  const known = (Object.keys(PATTERNS) as (keyof Errors)[]).find((key) =>
    PATTERNS[key].test(raw),
  );
  return known ? ERRORS[language][known] : raw;
}
