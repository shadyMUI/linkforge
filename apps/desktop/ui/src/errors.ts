// The service and the phone answer in English. These are the messages a person
// can act on; any other one is shown as it is.
//
// The first match wins, so a special message stands before a general one. The
// part in brackets is a detail of the system: it follows the translation.
const PATTERNS = {
  updateNotReady: /^No update is ready/,
  githubNoAnswer: /^GitHub did not answer: (.+)/s,
  githubBadAnswer: /^GitHub sent an? (?:unreadable|bad) answer: (.+)/s,
  updateUnverified: /^GitHub (?:reported an|did not report)/,
  updateNotStarted: /^The download did not start: (.+)/s,
  updateStopped: /^The download stopped: (.+)/s,
  updateDamaged: /^The downloaded file /,
  updateNotSaved: /^Cannot (?:save|keep|write) the (?:new AppImage|update(?: folder)?): (.+)/s,
  updatePath: /^The update path has characters/,
  updateNotInstalled:
    /^Cannot (?:find this program|replace the AppImage|start the (?:installer|package installer|new version)): (.+)/s,
  updateByHand: /^The package was saved in (.+)\. Install it by hand/s,
  updateUnsupported: /^This Linux package has no automatic|^Automatic updates are not supported/,
  folderMissing: /^The folder does not exist/,
  folderNotOpened: /^Cannot open the folder: (.+)/s,
  fileChanged: /^The file on the phone changed/,
  fileTooLarge: /^The file is too large to copy/,
  noPhone: /^No phone is connected/,
  alreadyConnected: /^A phone is already connected/,
  noAnswer: /^The phone did not answer/,
  timeout: /timed? ?out|no reply within/i,
  notANumber: /^This is not a phone number/,
  allowCalls: /^Allow phone calls/,
  allowContacts: /^Allow contacts/,
  allowSms: /^Allow SMS/,
  allowPhotoDelete: /^Allow all files access on the phone to delete photos/,
  allowFiles: /^Allow all files/,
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

/** The message in another language, with its detail; unknown ones stay as they are. */
export function translateError(raw: string, texts: Errors): string {
  for (const key of Object.keys(PATTERNS) as (keyof Errors)[]) {
    const match = PATTERNS[key].exec(raw);
    if (!match) continue;
    const detail = match[1];
    return detail ? `${texts[key].replace(/\.$/, "")}: ${detail}` : texts[key];
  }
  return raw;
}
