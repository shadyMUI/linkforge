import { useEffect, useId, useState } from "react";
import { searchContacts } from "./bridge";
import { errorText, t } from "./i18n";
import { Avatar, Icon } from "./parts";
import type { ContactView } from "./types";

const DIALABLE = /^\+?[\d\s().-]{2,}$/;

/** Search the phone's address book, or type a number. */
export function ContactPicker({
  label,
  onPick,
  autoFocus = false,
  action,
}: {
  label: string;
  onPick: (contact: ContactView) => void;
  autoFocus?: boolean;
  /** Icon of what a click on a row does. */
  action?: "calls";
}) {
  const [query, setQuery] = useState("");
  const [found, setFound] = useState<ContactView[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const id = useId();
  const typed = query.trim();
  const isNumber = DIALABLE.test(typed);

  useEffect(() => {
    if (!typed) {
      setFound(null);
      setProblem(null);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      searchContacts(typed).then(
        (contacts) => {
          if (cancelled) return;
          setFound(contacts);
          setProblem(null);
        },
        (failure) => {
          if (cancelled) return;
          setFound(null);
          setProblem(errorText(failure));
        },
      );
    }, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [typed]);

  const pick = (contact: ContactView) => {
    setQuery("");
    onPick(contact);
  };

  return (
    <div className="picker">
      <label htmlFor={id}>{label}</label>
      <form
        className="search"
        onSubmit={(event) => {
          event.preventDefault();
          if (isNumber) pick({ name: "", number: typed, label: "" });
        }}
      >
        <Icon name="search" />
        <input
          id={id}
          className="field"
          autoFocus={autoFocus}
          autoComplete="off"
          value={query}
          placeholder={t.toPlaceholder}
          onChange={(event) => setQuery(event.target.value)}
        />
      </form>
      {typed && (
        <ul className="rows">
          {isNumber && (
            <li>
              <button
                className="row-button"
                onClick={() => pick({ name: "", number: typed, label: "" })}
              >
                <Avatar name="#" />
                <span className="row-main">
                  <strong>{action ? t.callWho(typed) : t.useNumber(typed)}</strong>
                </span>
                {action && <Icon name={action} />}
              </button>
            </li>
          )}
          {found?.map((contact) => (
            <li key={`${contact.name}-${contact.number}`}>
              <button
                className="row-button"
                onClick={() => pick(contact)}
                aria-label={
                  action
                    ? `${t.callWho(contact.name)}, ${contact.number}`
                    : undefined
                }
              >
                <Avatar name={contact.name} />
                <span className="row-main">
                  <strong>{contact.name}</strong>
                  <span>
                    {contact.number}
                    {contact.label && `, ${contact.label}`}
                  </span>
                </span>
                {action && <Icon name={action} />}
              </button>
            </li>
          ))}
        </ul>
      )}
      {typed && !isNumber && found?.length === 0 && (
        <p className="note">{t.noContacts}</p>
      )}
      {problem && !isNumber && <p className="note warn">{problem}</p>}
    </div>
  );
}
