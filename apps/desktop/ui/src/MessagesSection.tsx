import { useEffect, useRef, useState } from "react";
import {
  closeThread,
  openThread,
  requestConversations,
  sendNewSms,
  sendSms,
} from "./bridge";
import { ContactPicker } from "./ContactPicker";
import { errorText, t } from "./i18n";
import { ago, Avatar, Empty, Icon, SectionHead } from "./parts";
import type { SectionProps } from "./App";
import type { ContactView } from "./types";

export function MessagesSection({
  snapshot,
  busy,
  run,
  compose,
  onCompose,
}: SectionProps & {
  /** Number to write to, an empty string for a blank message, null for none. */
  compose: string | null;
  onCompose: (number: string | null) => void;
}) {
  const { conversations, threadId, messages, smsError } = snapshot;
  const asked = useRef(false);

  useEffect(() => {
    if (!asked.current && conversations.length === 0) {
      asked.current = true;
      void run("conversations", requestConversations);
    }
  }, [conversations.length, run]);

  const open =
    threadId === null
      ? null
      : (conversations.find((item) => item.threadId === threadId) ?? null);
  const address = open?.address ?? messages[0]?.address ?? "";
  const detail = compose !== null || threadId !== null;

  return (
    <section className="section fill">
      <SectionHead title={t.messages}>
        <button
          className="button"
          disabled={busy === "conversations"}
          onClick={() => void run("conversations", requestConversations)}
        >
          <Icon name="refresh" size={18} />
          {t.refresh}
        </button>
        <button className="button primary" onClick={() => onCompose("")}>
          <Icon name="plus" size={18} />
          {t.newMessage}
        </button>
      </SectionHead>
      <div
        className={
          detail ? "split detail" : conversations.length > 0 ? "split" : "split none"
        }
      >
        <div className="split-list">
          {conversations.length === 0 ? (
            <Empty
              icon="messages"
              title={busy === "conversations" ? t.loading : t.noConversations}
              hint={busy === "conversations" ? undefined : t.noConversationsHint}
            />
          ) : (
            <ul className="rows">
              {conversations.map((item) => {
                const name = item.displayName || item.address;
                const current = compose === null && item.threadId === threadId;
                return (
                  <li key={item.threadId}>
                    <button
                      className={current ? "row-button current" : "row-button"}
                      aria-current={current ? "true" : undefined}
                      onClick={() => {
                        onCompose(null);
                        void run("thread", () => openThread(item.threadId));
                      }}
                    >
                      <Avatar name={name} />
                      <span className="row-main">
                        <strong>{name}</strong>
                        <span>{item.snippet}</span>
                      </span>
                      <span className="row-side">
                        <time>{ago(item.lastMessageUnixMs)}</time>
                        {item.unreadCount > 0 && (
                          <span className="badge">{t.unread(item.unreadCount)}</span>
                        )}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <div className="split-detail">
          {compose !== null ? (
            <NewMessage
              key={compose}
              number={compose}
              busy={busy}
              onClose={() => onCompose(null)}
              onSend={(contact, body) =>
                run("sms", () => sendNewSms(contact.number, body), {
                  text: t.messageSent(contact.name || contact.number),
                }).then((sent) => {
                  if (sent) {
                    onCompose(null);
                    void run("conversations", requestConversations);
                  }
                })
              }
            />
          ) : threadId === null ? (
            conversations.length > 0 && (
              <Empty
                icon="messages"
                title={t.pickConversation}
                hint={t.pickConversationHint}
              />
            )
          ) : (
            <>
              <header className="thread-head">
                <button
                  className="icon-button"
                  aria-label={t.allConversations}
                  title={t.allConversations}
                  onClick={() => void run("thread", closeThread)}
                >
                  <Icon name="back" />
                </button>
                <h2>{open?.displayName || address}</h2>
              </header>
              <Bubbles key={threadId} messages={messages} />
              {smsError && (
                <p className="note warn" role="alert">
                  {errorText(smsError)}
                </p>
              )}
              <Composer
                key={`write-${threadId}`}
                busy={busy === "sms"}
                disabled={!address}
                onSend={(body) =>
                  run("sms", () => sendSms(threadId, [address], body))
                }
              />
            </>
          )}
        </div>
      </div>
    </section>
  );
}

function Bubbles({
  messages,
}: {
  messages: SectionProps["snapshot"]["messages"];
}) {
  const end = useRef<HTMLLIElement>(null);
  const last = messages[messages.length - 1]?.messageId;
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [last]);
  if (messages.length === 0) {
    return <p className="note grow">{t.noMessages}</p>;
  }
  return (
    <ul className="bubbles">
      {messages.map((item) => (
        <li key={item.messageId} className={item.incoming ? "bubble" : "bubble mine"}>
          <p>{item.body}</p>
          <time>{ago(item.timestampUnixMs)}</time>
        </li>
      ))}
      <li ref={end} aria-hidden="true" />
    </ul>
  );
}

function smsParts(text: string): number {
  if (!text) return 0;
  const unicode = /[^\x00-\x7F]/.test(text);
  const single = unicode ? 70 : 160;
  const multi = unicode ? 67 : 153;
  return text.length <= single ? 1 : Math.ceil(text.length / multi);
}

function Composer({
  busy,
  disabled = false,
  onSend,
}: {
  busy: boolean;
  disabled?: boolean;
  onSend: (body: string) => Promise<unknown>;
}) {
  const [text, setText] = useState("");
  const parts = smsParts(text);
  const send = () => {
    const body = text.trim();
    if (!body || busy || disabled) return;
    void onSend(body).then((sent) => {
      // Keep the words when the phone did not send them.
      if (sent) setText("");
    });
  };
  return (
    <div className="composer-wrap">
    <form
      className="inline-form composer"
      onSubmit={(event) => {
        event.preventDefault();
        send();
      }}
    >
      <textarea
        className="field"
        rows={Math.min(5, text.split("\n").length)}
        value={text}
        aria-label={t.writeMessage}
        placeholder={t.writeMessage}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (
            event.key === "Enter" &&
            !event.shiftKey &&
            !event.nativeEvent.isComposing
          ) {
            event.preventDefault();
            send();
          }
        }}
      />
      <button
        className="button primary"
        type="submit"
        disabled={busy || disabled || !text.trim()}
      >
        {busy ? t.sending : t.send}
      </button>
    </form>
    {parts > 1 && <p className="note sms-parts">{t.smsParts(parts)}</p>}
    </div>
  );
}

function NewMessage({
  number,
  busy,
  onClose,
  onSend,
}: {
  number: string;
  busy: string | null;
  onClose: () => void;
  onSend: (contact: ContactView, body: string) => Promise<unknown>;
}) {
  const [contact, setContact] = useState<ContactView | null>(
    number ? { name: "", number, label: "" } : null,
  );
  return (
    <div className="new-message">
      <header className="thread-head">
        <button className="icon-button" aria-label={t.cancel} onClick={onClose}>
          <Icon name="back" />
        </button>
        <h2>{t.newMessage}</h2>
      </header>
      {contact ? (
        <>
          <p className="recipient">
            <Avatar name={contact.name} />
            <span className="row-main">
              <strong>{contact.name || contact.number}</strong>
              {contact.name && <span>{contact.number}</span>}
            </span>
            <button className="button quiet" onClick={() => setContact(null)}>
              {t.change}
            </button>
          </p>
          <p className="note grow">{t.smsNote}</p>
          <Composer busy={busy === "sms"} onSend={(body) => onSend(contact, body)} />
        </>
      ) : (
        <ContactPicker label={t.to} onPick={setContact} autoFocus />
      )}
    </div>
  );
}
