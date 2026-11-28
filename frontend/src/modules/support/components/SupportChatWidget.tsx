import {
  type FormEvent,
  type KeyboardEvent,
  useCallback,
  useEffect,
  useRef,
  useState
} from "react";

import { intlLocaleFor, useI18n } from "../../../i18n/LanguageContext";
import { parseApiTimestamp } from "../../../shared/formatters";
import { TurnstileSlot, useTurnstile } from "../../../shared/components/TurnstileSlot";
import { fetchMe as fetchCustomerMe } from "../../customer_auth/api/customerAuthApi";
import {
  ApiError,
  getCustomerAuthToken,
  getSupportAuthToken,
  setSupportAuthToken,
  subscribeSupportUnauthorized
} from "../../../shared/api/http";
import {
  closeSupportConversation,
  createSupportConversation,
  fetchSupportConversation,
  fetchSupportMessages,
  sendSupportMessage
} from "../api/supportApi";
import type { SupportConversation, SupportMessage } from "../types";

const SUPPORT_PANEL_ID = "guest-support-chat";
const MAX_MESSAGE_LENGTH = 2_000;

type ChatLoadState = "idle" | "loading" | "ready" | "error" | "expired";

type SupportChatWidgetProps = {
  customerAuthVersion?: number;
  customerEmail: string;
  defaultOpen?: boolean;
  isSuppressed?: boolean;
};

function isUnauthorized(error: unknown): boolean {
  return error instanceof ApiError && error.status === 401;
}

function formatMessageTime(value: string, locale: string): string {
  const date = parseApiTimestamp(value);
  return Number.isNaN(date.getTime())
    ? ""
    : date.toLocaleString(locale, {
        hour: "2-digit",
        minute: "2-digit",
        month: "short",
        day: "numeric"
      });
}

function sortMessages(messages: SupportMessage[]): SupportMessage[] {
  return [...messages].sort((first, second) => first.id - second.id);
}

export function SupportChatWidget({
  customerAuthVersion = 0,
  customerEmail,
  defaultOpen = false,
  isSuppressed = false
}: SupportChatWidgetProps) {
  const { lang, t } = useI18n();
  const locale = intlLocaleFor(lang);
  const [isOpen, setIsOpen] = useState(defaultOpen);
  const [conversation, setConversation] = useState<SupportConversation | null>(null);
  const [messages, setMessages] = useState<SupportMessage[]>([]);
  const [loadState, setLoadState] = useState<ChatLoadState>("idle");
  const [guestName, setGuestName] = useState("");
  const [guestEmail, setGuestEmail] = useState(customerEmail);
  const [guestOrderNumber, setGuestOrderNumber] = useState("");
  const [initialMessage, setInitialMessage] = useState("");
  const [draft, setDraft] = useState("");
  const [error, setError] = useState("");
  const [isStarting, setIsStarting] = useState(false);
  const [isSending, setIsSending] = useState(false);
  const [isClosing, setIsClosing] = useState(false);
  const [hasUnread, setHasUnread] = useState(false);
  const turnstile = useTurnstile();

  const launcherRef = useRef<HTMLButtonElement>(null);
  const guestNameRef = useRef<HTMLInputElement>(null);
  const guestEmailRef = useRef<HTMLInputElement>(null);
  const initialMessageRef = useRef<HTMLTextAreaElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const threadRef = useRef<HTMLOListElement>(null);
  const messagesRef = useRef<SupportMessage[]>([]);
  const latestMessageIdRef = useRef(0);
  const loadStateRef = useRef<ChatLoadState>("idle");
  const isOpenRef = useRef(defaultOpen);
  const shouldFocusAfterOpenRef = useRef(defaultOpen);
  const resumeAbortRef = useRef<AbortController | null>(null);
  const resumeInFlightRef = useRef(false);
  const pollInFlightRef = useRef(false);
  const didInitialOpenHydrateRef = useRef(false);
  const isStartingRef = useRef(false);
  const isSendingRef = useRef(false);
  const hasHydratedCollapsedPollRef = useRef(false);
  const mountedRef = useRef(true);

  const guestOrderPrefix = guestOrderNumber.trim()
    ? `Guest order #${guestOrderNumber.trim()}\n\n`
    : "";
  const maxInitialMessageLength = Math.max(0, MAX_MESSAGE_LENGTH - guestOrderPrefix.length);

  const replaceMessages = useCallback((next: SupportMessage[]) => {
    const byId = new Map(next.map((message) => [message.id, message]));
    const ordered = sortMessages([...byId.values()]);
    messagesRef.current = ordered;
    latestMessageIdRef.current = ordered.at(-1)?.id ?? 0;
    setMessages(ordered);
  }, []);

  const appendMessages = useCallback(
    (incoming: SupportMessage[], markCollapsedRepliesAsUnread = true) => {
      if (incoming.length === 0) {
        return;
      }

      const byId = new Map(messagesRef.current.map((message) => [message.id, message]));
      let receivedReplyWhileCollapsed = false;

      for (const message of incoming) {
        if (
          markCollapsedRepliesAsUnread &&
          !byId.has(message.id) &&
          message.author_kind === "admin" &&
          !isOpenRef.current
        ) {
          receivedReplyWhileCollapsed = true;
        }
        byId.set(message.id, message);
      }

      const ordered = sortMessages([...byId.values()]);
      messagesRef.current = ordered;
      latestMessageIdRef.current = ordered.at(-1)?.id ?? 0;
      setMessages(ordered);

      if (receivedReplyWhileCollapsed) {
        setHasUnread(true);
      }
    },
    []
  );

  const updateLoadState = useCallback((next: ChatLoadState) => {
    loadStateRef.current = next;
    setLoadState(next);
  }, []);

  const recoverFromExpiredSession = useCallback(() => {
    setSupportAuthToken(null);
    hasHydratedCollapsedPollRef.current = false;
    setHasUnread(false);
    setConversation(null);
    replaceMessages([]);
    updateLoadState("expired");
    setError(t("support.error.sessionExpired"));
  }, [replaceMessages, t, updateLoadState]);

  const messageForError = useCallback(
    (caught: unknown) => {
      if (caught instanceof ApiError && caught.isNetworkError) {
        return t("support.error.connection");
      }
      return caught instanceof ApiError ? caught.message : t("support.error.generic");
    },
    [t]
  );

  const loadExistingConversation = useCallback(async () => {
    if (!getSupportAuthToken()) {
      setConversation(null);
      replaceMessages([]);
      if (loadStateRef.current !== "expired") {
        updateLoadState("ready");
        setError("");
      }
      return;
    }

    if (resumeInFlightRef.current) {
      return;
    }

    resumeInFlightRef.current = true;
    const controller = new AbortController();
    resumeAbortRef.current?.abort();
    resumeAbortRef.current = controller;
    updateLoadState("loading");
    setError("");

    try {
      const [nextConversation, nextMessages] = await Promise.all([
        fetchSupportConversation(controller.signal),
        fetchSupportMessages(undefined, controller.signal)
      ]);

      if (controller.signal.aborted || !mountedRef.current) {
        return;
      }

      setConversation(nextConversation);
      replaceMessages(nextMessages);
      hasHydratedCollapsedPollRef.current = true;
      updateLoadState("ready");
    } catch (caught) {
      if (controller.signal.aborted || !mountedRef.current) {
        return;
      }

      if (isUnauthorized(caught)) {
        recoverFromExpiredSession();
        return;
      }

      updateLoadState("error");
      setError(messageForError(caught));
    } finally {
      if (resumeAbortRef.current === controller) {
        resumeAbortRef.current = null;
      }
      resumeInFlightRef.current = false;
    }
  }, [messageForError, recoverFromExpiredSession, replaceMessages, updateLoadState]);

  const closePanel = useCallback(() => {
    isOpenRef.current = false;
    resumeAbortRef.current?.abort();
    setIsOpen(false);
    queueMicrotask(() => launcherRef.current?.focus());
  }, []);

  const togglePanel = () => {
    if (isOpen) {
      closePanel();
      return;
    }

    isOpenRef.current = true;
    shouldFocusAfterOpenRef.current = true;
    setHasUnread(false);
    setIsOpen(true);
    void loadExistingConversation();
  };

  useEffect(() => {
    mountedRef.current = true;
    if (defaultOpen && !didInitialOpenHydrateRef.current) {
      didInitialOpenHydrateRef.current = true;
      void loadExistingConversation();
    }
    return () => {
      mountedRef.current = false;
      resumeAbortRef.current?.abort();
    };
  }, [defaultOpen, loadExistingConversation]);

  useEffect(() => {
    loadStateRef.current = loadState;
    messagesRef.current = messages;
    latestMessageIdRef.current = messages.at(-1)?.id ?? 0;
  }, [loadState, messages]);

  const [prevCustomerEmail, setPrevCustomerEmail] = useState(customerEmail);
  if (prevCustomerEmail !== customerEmail) {
    setPrevCustomerEmail(customerEmail);
    if (!customerEmail) {
      setGuestEmail("");
      setGuestName("");
    } else if (!guestEmail) {
      setGuestEmail(customerEmail);
    }
  }

  const [prevCustomerAuthVersion, setPrevCustomerAuthVersion] = useState(customerAuthVersion);
  if (prevCustomerAuthVersion !== customerAuthVersion) {
    setPrevCustomerAuthVersion(customerAuthVersion);
    if (!getSupportAuthToken()) {
      setConversation(null);
      setMessages([]);
      setHasUnread(false);
      setError("");
      setLoadState("ready");
      if (!customerEmail) {
        setGuestName("");
        setGuestEmail("");
      }
    }
  }

  useEffect(() => {
    return subscribeSupportUnauthorized(() => {
      recoverFromExpiredSession();
    });
  }, [recoverFromExpiredSession]);

  if (isSuppressed && isOpen) {
    setIsOpen(false);
  }

  useEffect(() => {
    if (!isSuppressed) {
      return;
    }

    isOpenRef.current = false;
    resumeAbortRef.current?.abort();
  }, [isSuppressed]);

  useEffect(() => {
    if (!isOpen || !getCustomerAuthToken()) {
      return;
    }

    let cancelled = false;

    void fetchCustomerMe()
      .then((payload) => {
        if (cancelled) {
          return;
        }
        setGuestEmail((current) => current || payload.account.email);
        setGuestName((current) => current || payload.account.display_name);
      })
      .catch(() => undefined);

    return () => {
      cancelled = true;
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen || loadState !== "ready" || !shouldFocusAfterOpenRef.current) {
      return;
    }

    shouldFocusAfterOpenRef.current = false;
    queueMicrotask(() => {
      if (conversation) {
        composerRef.current?.focus();
      } else if (!guestName.trim()) {
        guestNameRef.current?.focus();
      } else if (!guestEmail.trim()) {
        guestEmailRef.current?.focus();
      } else {
        initialMessageRef.current?.focus();
      }
    });
  }, [conversation, guestEmail, guestName, isOpen, loadState]);

  useEffect(() => {
    if (!isOpen) {
      return;
    }

    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        closePanel();
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [closePanel, isOpen]);

  const conversationId = conversation?.id ?? null;
  const conversationStatus = conversation?.status ?? null;
  const lastScrolledKeyRef = useRef<string>("");

  const pollMessages = useCallback(
    async (signal: AbortSignal, markCollapsedRepliesAsUnread = true): Promise<boolean> => {
      if (pollInFlightRef.current || !getSupportAuthToken()) {
        return false;
      }

      pollInFlightRef.current = true;

      try {
        const [nextConversation, incoming] = await Promise.all([
          fetchSupportConversation(signal),
          fetchSupportMessages(latestMessageIdRef.current || undefined, signal)
        ]);
        if (!signal.aborted && mountedRef.current) {
          setConversation((current) =>
            current &&
            current.id === nextConversation.id &&
            current.status === nextConversation.status &&
            current.updated_at === nextConversation.updated_at &&
            current.last_message_at === nextConversation.last_message_at &&
            current.assigned_admin_user_id === nextConversation.assigned_admin_user_id &&
            current.assigned_admin_display_name === nextConversation.assigned_admin_display_name
              ? current
              : nextConversation
          );
          appendMessages(incoming, markCollapsedRepliesAsUnread);
          return true;
        }
      } catch (caught) {
        if (signal.aborted || !mountedRef.current) {
          return false;
        }

        if (isUnauthorized(caught)) {
          recoverFromExpiredSession();
          return false;
        }

        setError(messageForError(caught));
        return false;
      } finally {
        pollInFlightRef.current = false;
      }

      return false;
    },
    [appendMessages, messageForError, recoverFromExpiredSession]
  );

  useEffect(() => {
    if (!isOpen || isSuppressed || conversationId === null || conversationStatus === "closed") {
      return;
    }

    const controller = new AbortController();
    const poll = () => {
      if (document.visibilityState === "visible" && !resumeInFlightRef.current) {
        void pollMessages(controller.signal);
      }
    };
    const onVisibilityChange = () => poll();

    const interval = window.setInterval(poll, 5_000);
    document.addEventListener("visibilitychange", onVisibilityChange);

    return () => {
      window.clearInterval(interval);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      controller.abort();
    };
  }, [conversationId, conversationStatus, isOpen, isSuppressed, pollMessages]);

  useEffect(() => {
    if (isOpen || isSuppressed || !getSupportAuthToken() || conversationStatus === "closed") {
      return;
    }

    const controller = new AbortController();
    const poll = () => {
      if (document.visibilityState !== "visible") {
        return;
      }

      const shouldHydrate = !hasHydratedCollapsedPollRef.current;
      void pollMessages(controller.signal, !shouldHydrate).then((didPoll) => {
        if (didPoll && shouldHydrate) {
          hasHydratedCollapsedPollRef.current = true;
        }
      });
    };
    const onVisibilityChange = () => poll();

    poll();
    const interval = window.setInterval(poll, 15_000);
    document.addEventListener("visibilitychange", onVisibilityChange);

    return () => {
      window.clearInterval(interval);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      controller.abort();
    };
  }, [conversationId, conversationStatus, isOpen, isSuppressed, pollMessages]);

  useEffect(() => {
    if (!isOpen || conversationId === null || !threadRef.current) {
      if (!isOpen) {
        lastScrolledKeyRef.current = "";
      }
      return;
    }

    const lastMessageId = messages[messages.length - 1]?.id ?? 0;
    const nextScrollKey = `${conversationId}:${messages.length}:${lastMessageId}`;
    if (lastScrolledKeyRef.current === nextScrollKey) {
      return;
    }
    lastScrolledKeyRef.current = nextScrollKey;
    threadRef.current.scrollTop = threadRef.current.scrollHeight;
  }, [conversationId, isOpen, messages]);

  const startConversation = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (isStartingRef.current) {
      return;
    }

    const name = guestName.trim();
    const email = guestEmail.trim().toLowerCase();
    const message = initialMessage.trim();
    const orderNumber = guestOrderNumber.trim();

    if (!name || !email || !message) {
      setError(t("support.error.required"));
      return;
    }

    if (!/^\S+@\S+\.\S+$/.test(email)) {
      setError(t("support.error.email"));
      return;
    }

    const body = orderNumber ? `Guest order #${orderNumber}\n\n${message}` : message;
    if (body.length > MAX_MESSAGE_LENGTH) {
      setError(t("support.error.generic"));
      return;
    }

    if (turnstile.isConfigured && !turnstile.token) {
      setError(t("support.error.turnstilePending"));
      return;
    }

    isStartingRef.current = true;
    setIsStarting(true);
    setError("");

    try {
      const response = await createSupportConversation(
        {
          guest_name: name,
          guest_email: email,
          message: body
        },
        turnstile.token
      );

      if (!mountedRef.current) {
        return;
      }

      setSupportAuthToken(response.token);
      hasHydratedCollapsedPollRef.current = true;
      setConversation(response.conversation);
      replaceMessages(response.messages);
      setInitialMessage("");
      setDraft("");
      setLoadState("ready");
    } catch (caught) {
      turnstile.reset();
      if (!mountedRef.current) {
        return;
      }
      setError(messageForError(caught));
    } finally {
      isStartingRef.current = false;
      if (mountedRef.current) {
        setIsStarting(false);
      }
    }
  };

  const sendMessage = async () => {
    if (isSendingRef.current) {
      return;
    }

    const body = draft.trim();

    if (!body) {
      setError(t("support.error.required"));
      return;
    }

    if (turnstile.isConfigured && !turnstile.token) {
      setError(t("support.error.turnstilePending"));
      return;
    }

    if (conversation?.status === "closed") {
      setError(t("support.closed"));
      return;
    }

    isSendingRef.current = true;
    setIsSending(true);
    setError("");

    try {
      const message = await sendSupportMessage(body, turnstile.token);
      if (!mountedRef.current) {
        return;
      }
      appendMessages([message]);
      setDraft("");
      // Each send consumes the token; reset so the widget issues a fresh one for the next.
      turnstile.reset();
    } catch (caught) {
      turnstile.reset();
      if (!mountedRef.current) {
        return;
      }
      if (isUnauthorized(caught)) {
        recoverFromExpiredSession();
        return;
      }
      setError(messageForError(caught));
    } finally {
      isSendingRef.current = false;
      if (mountedRef.current) {
        setIsSending(false);
      }
    }
  };

  const closeConversation = async () => {
    if (!conversation || conversation.status === "closed") {
      return;
    }

    setIsClosing(true);
    setError("");

    try {
      const updated = await closeSupportConversation();
      if (mountedRef.current) {
        setConversation(updated);
      }
    } catch (caught) {
      if (!mountedRef.current) {
        return;
      }
      if (isUnauthorized(caught)) {
        recoverFromExpiredSession();
        return;
      }
      if (caught instanceof ApiError && caught.status === 400 && getSupportAuthToken()) {
        try {
          const latest = await fetchSupportConversation();
          if (mountedRef.current) {
            setConversation(latest);
          }
        } catch {
          // Preserve original error message if refresh also fails.
        }
      }
      setError(messageForError(caught));
    } finally {
      if (mountedRef.current) {
        setIsClosing(false);
      }
    }
  };

  const retry = () => {
    if (getSupportAuthToken()) {
      void loadExistingConversation();
      return;
    }

    setError("");
    updateLoadState("ready");
  };

  const handleComposerKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void sendMessage();
    }
  };

  if (isSuppressed) {
    return null;
  }

  const isConversationClosed = conversation?.status === "closed";
  const launcherLabel = hasUnread
    ? `${t("support.launcher")} (${t("support.unread")})`
    : isOpen
      ? t("support.closePanel")
      : t("support.launcher");

  return (
    <div className={`support-chat-widget ${isOpen ? "support-chat-widget--open" : ""}`}>
      {isOpen ? (
        <section
          aria-describedby={`${SUPPORT_PANEL_ID}-description`}
          aria-labelledby={`${SUPPORT_PANEL_ID}-title`}
          className="support-chat-panel"
          id={SUPPORT_PANEL_ID}
          role="dialog"
        >
          <header className="support-chat-panel__header">
            <div>
              <p className="support-chat-panel__eyebrow">{t("support.eyebrow")}</p>
              <h2 id={`${SUPPORT_PANEL_ID}-title`}>{t("support.title")}</h2>
              <p id={`${SUPPORT_PANEL_ID}-description`}>{t("support.instructions")}</p>
            </div>
            <button
              aria-label={t("support.closePanel")}
              className="support-chat-panel__close"
              onClick={closePanel}
              type="button"
            >
              <span aria-hidden="true">×</span>
            </button>
          </header>

          {error ? (
            <div className="support-chat-error" role="alert">
              <p>{error}</p>
              {loadState === "error" ? (
                <button onClick={retry} type="button">
                  {t("support.retry")}
                </button>
              ) : null}
            </div>
          ) : null}

          {loadState === "loading" ? (
            <div className="support-chat-empty" role="status">
              {t("support.loading")}
            </div>
          ) : conversation ? (
            <>
              <div className="support-chat-status-row">
                <span className={`support-chat-status support-chat-status--${conversation.status}`}>
                  {t(`support.status.${conversation.status}`)}
                </span>
                {conversation.status !== "closed" ? (
                  <button
                    className="support-chat-close-conversation"
                    disabled={isClosing}
                    onClick={() => void closeConversation()}
                    type="button"
                  >
                    {isClosing ? t("support.closing") : t("support.closeConversation")}
                  </button>
                ) : null}
              </div>

              <ol
                aria-label={t("support.thread")}
                aria-live="polite"
                className="support-chat-thread"
                ref={threadRef}
              >
                {messages.map((message) => (
                  <li
                    className={`support-chat-message support-chat-message--${message.author_kind}`}
                    key={message.id}
                  >
                    <div className="support-chat-message__meta">
                      <strong>
                        {message.author_kind === "guest" ? t("support.you") : t("support.team")}
                      </strong>
                      <time dateTime={message.created_at}>
                        {formatMessageTime(message.created_at, locale)}
                      </time>
                    </div>
                    <p>{message.body}</p>
                  </li>
                ))}
              </ol>

              {isConversationClosed ? (
                <div className="support-chat-closed-state">
                  <p className="support-chat-closed-note">{t("support.closed")}</p>
                  <button
                    className="support-chat-start-form__submit"
                    onClick={() => {
                      setSupportAuthToken(null);
                      setConversation(null);
                      replaceMessages([]);
                      hasHydratedCollapsedPollRef.current = false;
                      setHasUnread(false);
                      setError("");
                      setLoadState("idle");
                    }}
                    type="button"
                  >
                    {t("support.startNewConversation")}
                  </button>
                </div>
              ) : (
                <div className="support-chat-composer">
                  <label htmlFor="support-chat-message">{t("support.message")}</label>
                  <textarea
                    aria-describedby="support-chat-message-hint"
                    disabled={isSending}
                    id="support-chat-message"
                    maxLength={MAX_MESSAGE_LENGTH}
                    onChange={(event) => setDraft(event.target.value)}
                    onKeyDown={handleComposerKeyDown}
                    placeholder={t("support.messagePlaceholder")}
                    ref={composerRef}
                    rows={3}
                    value={draft}
                  />
                  <TurnstileSlot turnstile={turnstile} />
                  <div className="support-chat-composer__actions">
                    <span id="support-chat-message-hint">{t("support.sendHint")}</span>
                    <button
                      disabled={
                        isSending || !draft.trim() || (turnstile.isConfigured && !turnstile.token)
                      }
                      onClick={() => void sendMessage()}
                      type="button"
                    >
                      {isSending ? t("support.sending") : t("support.send")}
                    </button>
                  </div>
                </div>
              )}
            </>
          ) : (
            <form className="support-chat-start-form" onSubmit={startConversation}>
              {loadState === "expired" ? (
                <p className="support-chat-expired">{t("support.newConversation")}</p>
              ) : null}
              <p className="support-chat-welcome">{t("support.welcome")}</p>
              <fieldset className="support-chat-details">
                <legend>{t("support.guestDetails")}</legend>
                <label>
                  <span>{t("support.name")}</span>
                  <input
                    autoComplete="name"
                    disabled={isStarting}
                    onChange={(event) => setGuestName(event.target.value)}
                    ref={guestNameRef}
                    required
                    value={guestName}
                  />
                </label>
                <label>
                  <span>{t("support.email")}</span>
                  <input
                    autoComplete="email"
                    disabled={isStarting}
                    onChange={(event) => setGuestEmail(event.target.value)}
                    ref={guestEmailRef}
                    required
                    type="email"
                    value={guestEmail}
                  />
                </label>
              </fieldset>
              <fieldset className="support-chat-details">
                <legend>{t("support.orderLookup")}</legend>
                <label>
                  <span>{t("support.orderNumberOptional")}</span>
                  <input
                    disabled={isStarting}
                    inputMode="numeric"
                    min="1"
                    onChange={(event) => setGuestOrderNumber(event.target.value)}
                    placeholder={t("support.orderNumberPlaceholder")}
                    type="number"
                    value={guestOrderNumber}
                  />
                </label>
                <p>{t("support.orderLookupHint")}</p>
              </fieldset>
              <label>
                <span>{t("support.firstMessage")}</span>
                <textarea
                  disabled={isStarting}
                  maxLength={maxInitialMessageLength}
                  onChange={(event) => setInitialMessage(event.target.value)}
                  placeholder={t("support.firstMessagePlaceholder")}
                  ref={initialMessageRef}
                  required
                  rows={4}
                  value={initialMessage}
                />
              </label>
              <TurnstileSlot turnstile={turnstile} />
              <button
                className="support-chat-start-form__submit"
                disabled={isStarting || (turnstile.isConfigured && !turnstile.token)}
                type="submit"
              >
                {isStarting ? t("support.starting") : t("support.start")}
              </button>
            </form>
          )}
        </section>
      ) : null}

      <button
        aria-controls={SUPPORT_PANEL_ID}
        aria-expanded={isOpen}
        aria-label={launcherLabel}
        className="support-chat-launcher"
        onClick={togglePanel}
        ref={launcherRef}
        type="button"
      >
        <span aria-hidden="true" className="support-chat-launcher__icon">
          ◌
        </span>
        <span>{t("support.launcher")}</span>
        {hasUnread ? (
          <span aria-label={t("support.unread")} className="support-chat-launcher__badge" />
        ) : null}
      </button>
    </div>
  );
}
