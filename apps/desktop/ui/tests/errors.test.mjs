// The messages of the shell and the service in the other languages.
// Run with `npm test`.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { translateError } from "../src/errors.ts";
import { deErrors } from "../src/lang/de.ts";
import { esErrors } from "../src/lang/es.ts";
import { frErrors } from "../src/lang/fr.ts";
import { itErrors } from "../src/lang/it.ts";

const LANGUAGES = { it: itErrors, de: deErrors, es: esErrors, fr: frErrors };

test("deleting photos has its own message", () => {
  const raw = "Allow all files access on the phone to delete photos.";
  assert.equal(translateError(raw, itErrors), itErrors.allowPhotoDelete);
  assert.equal(
    translateError("Allow all files access on the phone.", itErrors),
    itErrors.allowFiles,
  );
});

test("an update message keeps its detail and is not taken for the phone", () => {
  assert.equal(
    translateError("GitHub did not answer: timeout: global", itErrors),
    "GitHub non ha risposto: timeout: global",
  );
  assert.equal(
    translateError("Cannot save the update: disk full", deErrors),
    "Das Update konnte nicht gespeichert werden: disk full",
  );
  assert.equal(
    translateError(
      "The package was saved in /tmp/a.b.deb. Install it by hand to finish the update.",
      esErrors,
    ),
    "Para terminar la actualización, instala a mano este paquete: /tmp/a.b.deb",
  );
});

test("every update message is translated", () => {
  const source = readFileSync(
    new URL("../../src-tauri/src/update.rs", import.meta.url),
    "utf8",
  ).split("#[cfg(test)]")[0];
  const messages = [...source.matchAll(/"([A-Z][^"\n]* [^"\n]*)"/g)]
    .map((match) => match[1].replace(/\{[^}]*\}/g, "detail"))
    .filter((text) => text !== "No newer release is available.");
  assert.ok(messages.length > 20, `only ${messages.length} messages found`);
  for (const raw of messages) {
    for (const [name, texts] of Object.entries(LANGUAGES)) {
      assert.notEqual(translateError(raw, texts), raw, `${name}: ${raw}`);
    }
  }
});

test("file and folder messages are translated", () => {
  const known = {
    "The folder does not exist.": "folderMissing",
    "The file on the phone changed. Try again.": "fileChanged",
    "The file is too large to copy.": "fileTooLarge",
    "This photo is too large to copy.": "photoTooLarge",
  };
  for (const [raw, key] of Object.entries(known)) {
    for (const texts of Object.values(LANGUAGES)) {
      assert.equal(translateError(raw, texts), texts[key]);
    }
  }
  assert.equal(translateError("something else", itErrors), "something else");
});
