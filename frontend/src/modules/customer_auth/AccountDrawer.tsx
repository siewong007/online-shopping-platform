import { type FormEvent, type KeyboardEvent, useEffect, useId, useRef, useState } from "react";

import { fulfillmentLabel } from "../../app/utils";
import { intlLocaleFor, useI18n } from "../../i18n/LanguageContext";
import {
  confirmPasswordReset,
  fetchMe as fetchCustomerMe,
  fetchSessions as fetchCustomerSessions,
  login as loginCustomer,
  logout as logoutCustomer,
  logoutOtherSessions as logoutCustomerOtherSessions,
  logoutSession as logoutCustomerSession,
  register as registerCustomer,
  requestPasswordReset
} from "./api/customerAuthApi";
import {
  fetchBenefits as fetchCustomerPortalBenefits,
  fetchMembership as fetchCustomerPortalMembership,
  fetchTransactions as fetchCustomerPortalTransactions
} from "../customer_portal/api/customerPortalApi";
import { lookupCustomer } from "../customer/api/customerApi";
import type { CustomerLookupPayload } from "../customer/types";
import {
  ApiError,
  getCustomerAuthToken,
  setCustomerAuthToken,
  subscribeCustomerUnauthorized
} from "../../shared/api/http";
import { acquireModalInert } from "../../shared/components/modalInert";
import { TurnstileSlot, useTurnstile } from "../../shared/components/TurnstileSlot";
import { currencyFromCents, formatRelativeTime, parseApiTimestamp } from "../../shared/formatters";
import { normalizeError } from "../../shared/notifications";
import type {
  CustomerLoginInput,
  CustomerMePayload,
  CustomerRegisterInput,
  CustomerSession,
  CustomerTransactionsPayload,
  FulfillmentStatus,
  MembershipBenefitsPayload,
  MembershipPayload
} from "../../types";
import type { PublicOffersPayload } from "../offers/types";

type AccountDrawerProps = {
  open: boolean;
  customerAccountEmail: string;
  initialAuthView?: AccountAuthView;
  initialLookupOrderId?: number | null;
  onApplyVoucher?: (code: string) => void;
  onAuthenticated: (email: string) => void;
  onClose: () => void;
  onConsumeResetToken?: () => void;
  onGrabPromotion?: (promotionId: number) => void;
  onLoggedOut?: () => void;
  publicOffers?: PublicOffersPayload | null;
  resetToken?: string | null;
};

export type AccountAuthView = "login" | "register" | "lookup" | "forgot" | "reset";
type AccountAuthTab = "login" | "register" | "lookup";
type AccountPortalTab = "transactions" | "membership" | "benefits" | "sessions";
type PortalLoadStatus = "idle" | "loading" | "success" | "not-found" | "error";

const AUTH_TABS: AccountAuthTab[] = ["login", "register", "lookup"];
const PORTAL_TRANSACTIONS_PAGE_SIZE = 20;
const PORTAL_TABS: AccountPortalTab[] = ["transactions", "membership", "benefits", "sessions"];
const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex="-1"])';

const emptyCustomerAuthForm: CustomerRegisterInput = {
  email: "",
  password: "",
  display_name: ""
};

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (element) => {
      if (element.closest('[hidden], [aria-hidden="true"]')) {
        return false;
      }

      const style = window.getComputedStyle(element);
      return style.display !== "none" && style.visibility !== "hidden";
    }
  );
}

function parseTimestamp(value: string): Date | null {
  const date = parseApiTimestamp(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

function formatAccountDate(value: string, locale: string): string {
  const date = parseTimestamp(value);
  if (!date) {
    return value;
  }

  return new Intl.DateTimeFormat(locale, {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit"
  }).format(date);
}

function formatRelativeTimeLocalized(value: string, locale: string): string {
  const date = parseTimestamp(value);
  if (!date) {
    return value;
  }

  const diffMinutes = Math.round((Date.now() - date.getTime()) / 60000);
  try {
    const rtf = new Intl.RelativeTimeFormat(locale, { numeric: "auto", style: "short" });
    if (Math.abs(diffMinutes) < 1) {
      return rtf.format(0, "second");
    }
    if (Math.abs(diffMinutes) < 60) {
      return rtf.format(-diffMinutes, "minute");
    }
    const diffHours = Math.round(diffMinutes / 60);
    if (Math.abs(diffHours) < 24) {
      return rtf.format(-diffHours, "hour");
    }
    const diffDays = Math.round(diffHours / 24);
    return rtf.format(-diffDays, "day");
  } catch {
    return formatRelativeTime(value);
  }
}

function customerSessionDeviceLabel(userAgent: string | null, unknownDeviceLabel: string): string {
  if (!userAgent) return unknownDeviceLabel;

  const browser = userAgent.includes("Edg/")
    ? "Microsoft Edge"
    : userAgent.includes("Firefox/")
      ? "Firefox"
      : userAgent.includes("Chrome/")
        ? "Chrome"
        : userAgent.includes("Safari/")
          ? "Safari"
          : "Browser";
  const platform =
    userAgent.includes("iPhone") || userAgent.includes("iPad")
      ? "iOS"
      : userAgent.includes("Android")
        ? "Android"
        : userAgent.includes("Mac OS")
          ? "macOS"
          : userAgent.includes("Windows")
            ? "Windows"
            : userAgent.includes("Linux")
              ? "Linux"
              : "";

  return platform ? `${browser} on ${platform}` : browser;
}

export function AccountDrawer({
  open,
  customerAccountEmail,
  initialAuthView,
  initialLookupOrderId = null,
  onApplyVoucher,
  onAuthenticated,
  onClose,
  onConsumeResetToken,
  onGrabPromotion,
  onLoggedOut,
  publicOffers,
  resetToken = null
}: AccountDrawerProps) {
  const { lang, t } = useI18n();
  const locale = intlLocaleFor(lang);
  const baseId = useId();

  const [session, setSession] = useState<CustomerMePayload | null>(null);
  const [restoreStatus, setRestoreStatus] = useState<"idle" | "restoring" | "failed">("idle");
  const [authView, setAuthView] = useState<AccountAuthView>(() =>
    resetToken ? "reset" : (initialAuthView ?? (initialLookupOrderId != null ? "lookup" : "login"))
  );
  const [authForm, setAuthForm] = useState<CustomerRegisterInput>(() => {
    const email = customerAccountEmail.trim();
    return email ? { ...emptyCustomerAuthForm, email } : emptyCustomerAuthForm;
  });
  const [showPassword, setShowPassword] = useState(false);
  const [authStatus, setAuthStatus] = useState<"idle" | "loading" | "error">("idle");
  const [authError, setAuthError] = useState("");

  const [lookupEmail, setLookupEmail] = useState(() => customerAccountEmail.trim());
  const [lookupOrderIdDraft, setLookupOrderIdDraft] = useState(() =>
    initialLookupOrderId != null ? String(initialLookupOrderId) : ""
  );
  const [lookupStatus, setLookupStatus] = useState<PortalLoadStatus>("idle");
  const [lookupPayload, setLookupPayload] = useState<CustomerLookupPayload | null>(null);
  const [lookupError, setLookupError] = useState("");

  const [forgotEmail, setForgotEmail] = useState("");
  const [forgotStatus, setForgotStatus] = useState<"idle" | "loading" | "sent" | "error">("idle");
  const [forgotError, setForgotError] = useState("");

  const [resetPasswordDraft, setResetPasswordDraft] = useState("");
  const [resetConfirmDraft, setResetConfirmDraft] = useState("");
  const [resetStatus, setResetStatus] = useState<"idle" | "loading" | "error">("idle");
  const [resetError, setResetError] = useState("");

  const [portalTab, setPortalTab] = useState<AccountPortalTab>("transactions");

  const [membership, setMembership] = useState<MembershipPayload | null>(null);
  const [membershipStatus, setMembershipStatus] = useState<PortalLoadStatus>("idle");
  const [membershipRetry, setMembershipRetry] = useState(0);

  const [benefits, setBenefits] = useState<MembershipBenefitsPayload | null>(null);
  const [benefitsStatus, setBenefitsStatus] = useState<PortalLoadStatus>("idle");
  const [benefitsRetry, setBenefitsRetry] = useState(0);

  const [transactions, setTransactions] = useState<CustomerTransactionsPayload | null>(null);
  const [transactionsStatus, setTransactionsStatus] = useState<PortalLoadStatus>("idle");
  const [transactionsOffset, setTransactionsOffset] = useState(0);
  const [transactionsRetry, setTransactionsRetry] = useState(0);

  const [customerSessions, setCustomerSessions] = useState<CustomerSession[]>([]);
  const [customerSessionsStatus, setCustomerSessionsStatus] = useState<PortalLoadStatus>("idle");
  const [customerSessionsError, setCustomerSessionsError] = useState("");
  const [sessionsRetry, setSessionsRetry] = useState(0);
  const [sessionActionId, setSessionActionId] = useState<number | "others" | null>(null);
  const [confirmRevokeOthers, setConfirmRevokeOthers] = useState(false);
  const [copiedVoucherCode, setCopiedVoucherCode] = useState<string | null>(null);
  const [copyError, setCopyError] = useState("");

  const drawerRef = useRef<HTMLElement | null>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  const authTabRefs = useRef<Record<AccountAuthTab, HTMLButtonElement | null>>({
    login: null,
    register: null,
    lookup: null
  });
  const tabRefs = useRef<Record<AccountPortalTab, HTMLButtonElement | null>>({
    transactions: null,
    membership: null,
    benefits: null,
    sessions: null
  });
  const copyTimeoutRef = useRef<number | null>(null);
  const lookupGenerationRef = useRef(0);
  const isLoggingOutRef = useRef(false);
  const turnstile = useTurnstile();
  const onAuthenticatedRef = useRef(onAuthenticated);
  const onLoggedOutRef = useRef(onLoggedOut);
  const authViewOnReset = Boolean(resetToken);

  useEffect(() => {
    onCloseRef.current = onClose;
    onAuthenticatedRef.current = onAuthenticated;
    onLoggedOutRef.current = onLoggedOut;
  }, [onAuthenticated, onClose, onLoggedOut]);

  useEffect(() => {
    return subscribeCustomerUnauthorized(() => {
      if (isLoggingOutRef.current) {
        return;
      }
      setSession(null);
      setRestoreStatus("idle");
      setAuthView(resetToken ? "reset" : "login");
      setAuthForm(emptyCustomerAuthForm);
      setForgotEmail("");
      setAuthStatus("error");
      setAuthError(t("account.sessionExpired"));
      setLookupEmail("");
      setLookupOrderIdDraft("");
      setLookupPayload(null);
      setLookupStatus("idle");
      setLookupError("");
      setMembership(null);
      setMembershipStatus("idle");
      setBenefits(null);
      setBenefitsStatus("idle");
      setTransactions(null);
      setTransactionsStatus("idle");
      setTransactionsOffset(0);
      setCustomerSessions([]);
      setCustomerSessionsStatus("idle");
      setCustomerSessionsError("");
      setSessionActionId(null);
      setConfirmRevokeOthers(false);
      onLoggedOutRef.current?.();
    });
  }, [resetToken, t]);

  useEffect(() => {
    return () => {
      if (copyTimeoutRef.current !== null) {
        window.clearTimeout(copyTimeoutRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (session) {
      onAuthenticatedRef.current(session.account.email);
    }
  }, [session]);

  const prefillEmailKey = open ? customerAccountEmail.trim() : "";
  const [prevPrefillEmailKey, setPrevPrefillEmailKey] = useState(prefillEmailKey);
  if (prevPrefillEmailKey !== prefillEmailKey) {
    setPrevPrefillEmailKey(prefillEmailKey);
    if (prefillEmailKey && !authForm.email.trim()) {
      setAuthForm((current) => ({ ...current, email: prefillEmailKey }));
    }
  }

  const [prevResetToken, setPrevResetToken] = useState(resetToken);
  if (prevResetToken !== resetToken) {
    setPrevResetToken(resetToken);
    if (resetToken) {
      setAuthView("reset");
      setResetPasswordDraft("");
      setResetConfirmDraft("");
      setResetStatus("idle");
      setResetError("");
    }
  }

  const [prevOpen, setPrevOpen] = useState(open);
  if (prevOpen !== open) {
    setPrevOpen(open);
    if (!open) {
      setRestoreStatus("idle");
    } else {
      if (resetToken) {
        setAuthView("reset");
      } else if (initialAuthView) {
        setAuthView(initialAuthView);
      } else if (initialLookupOrderId != null) {
        setAuthView("lookup");
      }
      if (initialLookupOrderId != null) {
        setLookupOrderIdDraft(String(initialLookupOrderId));
      }
      if (customerAccountEmail.trim() && !lookupEmail.trim()) {
        setLookupEmail(customerAccountEmail.trim());
      }
      if (!getCustomerAuthToken()) {
        setSession(null);
        setRestoreStatus("idle");
      } else {
        setRestoreStatus("restoring");
      }
    }
  }

  useEffect(() => {
    if (!open || authViewOnReset || !getCustomerAuthToken()) {
      return;
    }

    let cancelled = false;

    void (async () => {
      try {
        const payload = await fetchCustomerMe();
        if (!cancelled) {
          setSession(payload);
          setRestoreStatus("idle");
        }
      } catch (error) {
        // Only a real 401 means the session is invalid — a network/API-down error should
        // leave the stored token alone so the drawer can recover once the API is back.
        if (error instanceof ApiError && !error.isNetworkError && error.status === 401) {
          setCustomerAuthToken(null);
        }
        if (!cancelled) {
          setSession(null);
          setRestoreStatus("failed");
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [authViewOnReset, open]);

  useEffect(() => {
    if (!open) {
      return;
    }

    openerRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";

    const drawer = drawerRef.current;
    const releaseInert = acquireModalInert(drawer?.parentElement ?? drawer);

    if (drawer) {
      (getFocusableElements(drawer)[0] ?? drawer).focus();
    }

    const handleKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
        return;
      }

      if (event.key !== "Tab" || !drawer) {
        return;
      }

      const elements = getFocusableElements(drawer);
      if (elements.length === 0) {
        event.preventDefault();
        drawer.focus();
        return;
      }

      const first = elements[0];
      const last = elements[elements.length - 1];
      const active = document.activeElement as HTMLElement | null;

      if (!active || active === drawer || !drawer.contains(active)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
      } else if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
      document.body.style.overflow = previousOverflow;
      releaseInert();
      const previousFocus = openerRef.current;
      openerRef.current = null;
      if (previousFocus?.isConnected) {
        previousFocus.focus();
      }
    };
  }, [open]);

  const isRestoringSession =
    open &&
    !session &&
    Boolean(getCustomerAuthToken()) &&
    restoreStatus !== "failed" &&
    authStatus === "idle";

  useEffect(() => {
    const drawer = drawerRef.current;
    if (!open || !drawer || drawer.contains(document.activeElement)) {
      return;
    }

    (getFocusableElements(drawer)[0] ?? drawer).focus();
  }, [authView, isRestoringSession, open, portalTab, session]);

  const sessionKey = open && session ? String(session.account.id) : "";

  const membershipLoadKey = sessionKey ? `${sessionKey}:${membershipRetry}` : "";
  const [prevMembershipLoadKey, setPrevMembershipLoadKey] = useState(membershipLoadKey);
  if (prevMembershipLoadKey !== membershipLoadKey) {
    setPrevMembershipLoadKey(membershipLoadKey);
    if (membershipLoadKey) {
      setMembershipStatus("loading");
    }
  }

  useEffect(() => {
    if (!open || !session) {
      return;
    }

    let cancelled = false;

    void (async () => {
      try {
        const payload = await fetchCustomerPortalMembership();
        if (!cancelled) {
          setMembership(payload);
          setMembershipStatus("success");
        }
      } catch (error) {
        if (cancelled) {
          return;
        }
        if (error instanceof ApiError && !error.isNetworkError && error.status === 404) {
          setMembership(null);
          setMembershipStatus("not-found");
        } else {
          // Account data must fail closed; never substitute another customer's demo records.
          setMembership(null);
          setMembershipStatus("error");
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [membershipRetry, open, session]);

  const benefitsLoadKey = sessionKey ? `${sessionKey}:${benefitsRetry}` : "";
  const [prevBenefitsLoadKey, setPrevBenefitsLoadKey] = useState(benefitsLoadKey);
  if (prevBenefitsLoadKey !== benefitsLoadKey) {
    setPrevBenefitsLoadKey(benefitsLoadKey);
    if (benefitsLoadKey) {
      setBenefitsStatus("loading");
    }
  }

  useEffect(() => {
    if (!open || !session) {
      return;
    }

    let cancelled = false;

    void (async () => {
      try {
        const payload = await fetchCustomerPortalBenefits();
        if (!cancelled) {
          setBenefits(payload);
          setBenefitsStatus("success");
        }
      } catch (error) {
        if (cancelled) {
          return;
        }
        if (error instanceof ApiError && !error.isNetworkError && error.status === 401) {
          setBenefitsStatus("error");
        } else {
          setBenefits(null);
          setBenefitsStatus("error");
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [benefitsRetry, open, session]);

  const transactionsLoadKey = sessionKey
    ? `${sessionKey}:${transactionsOffset}:${transactionsRetry}`
    : "";
  const [prevTransactionsLoadKey, setPrevTransactionsLoadKey] = useState(transactionsLoadKey);
  if (prevTransactionsLoadKey !== transactionsLoadKey) {
    setPrevTransactionsLoadKey(transactionsLoadKey);
    if (transactionsLoadKey) {
      setTransactionsStatus("loading");
    }
  }

  useEffect(() => {
    if (!open || !session) {
      return;
    }

    let cancelled = false;

    void (async () => {
      try {
        const payload = await fetchCustomerPortalTransactions({
          limit: PORTAL_TRANSACTIONS_PAGE_SIZE,
          offset: transactionsOffset
        });
        if (!cancelled) {
          setTransactions(payload);
          setTransactionsStatus("success");
        }
      } catch (error) {
        if (cancelled) {
          return;
        }
        if (error instanceof ApiError && !error.isNetworkError && error.status === 401) {
          setTransactionsStatus("error");
        } else {
          setTransactions(null);
          setTransactionsStatus("error");
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [open, session, transactionsOffset, transactionsRetry]);

  const sessionsLoadKey =
    sessionKey && portalTab === "sessions" ? `${sessionKey}:${sessionsRetry}` : "";
  const [prevSessionsLoadKey, setPrevSessionsLoadKey] = useState(sessionsLoadKey);
  if (prevSessionsLoadKey !== sessionsLoadKey) {
    setPrevSessionsLoadKey(sessionsLoadKey);
    if (sessionsLoadKey) {
      setCustomerSessionsStatus("loading");
      setCustomerSessionsError("");
    }
  }

  useEffect(() => {
    if (!open || !session || portalTab !== "sessions") {
      return;
    }

    let cancelled = false;

    void (async () => {
      try {
        const payload = await fetchCustomerSessions();
        if (!cancelled) {
          setCustomerSessions(payload);
          setCustomerSessionsStatus("success");
        }
      } catch (error) {
        if (!cancelled) {
          setCustomerSessionsStatus("error");
          setCustomerSessionsError(
            normalizeError(error, { operation: "load signed-in devices", scope: "customer-auth" })
              .userMessage
          );
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [open, portalTab, session, sessionsRetry]);

  const handleCopyVoucherCode = async (code: string) => {
    let copied = false;
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(code);
        copied = true;
      }
    } catch {
      copied = false;
    }

    if (!copied && typeof document !== "undefined") {
      const textarea = document.createElement("textarea");
      textarea.value = code;
      textarea.setAttribute("readonly", "");
      textarea.style.position = "fixed";
      textarea.style.opacity = "0";
      document.body.appendChild(textarea);
      textarea.select();
      try {
        copied = document.execCommand("copy");
      } catch {
        copied = false;
      } finally {
        textarea.remove();
      }
    }

    if (!copied) {
      setCopiedVoucherCode(null);
      setCopyError(t("account.copyFailed", { code }));
      return;
    }

    setCopyError("");
    setCopiedVoucherCode(code);
    if (copyTimeoutRef.current !== null) {
      window.clearTimeout(copyTimeoutRef.current);
    }
    copyTimeoutRef.current = window.setTimeout(() => {
      setCopiedVoucherCode(null);
    }, 2000);
  };

  const submitLookup = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const cleanedOrderId = lookupOrderIdDraft.trim().replace(/^#/, "");
    const parsedOrderId = /^\d+$/.test(cleanedOrderId) ? Number.parseInt(cleanedOrderId, 10) : NaN;
    if (!Number.isSafeInteger(parsedOrderId) || parsedOrderId <= 0) {
      setLookupStatus("error");
      setLookupError(t("account.lookupInvalidOrderId"));
      return;
    }

    const requestGeneration = ++lookupGenerationRef.current;
    setLookupStatus("loading");
    setLookupError("");
    setLookupPayload(null);

    try {
      const payload = await lookupCustomer(lookupEmail.trim(), parsedOrderId);
      if (lookupGenerationRef.current !== requestGeneration) return;
      setLookupPayload(payload);
      setLookupStatus(payload.orders.length > 0 ? "success" : "not-found");
    } catch (error) {
      if (lookupGenerationRef.current !== requestGeneration) return;
      if (error instanceof ApiError && error.status === 404) {
        setLookupStatus("not-found");
        return;
      }
      setLookupStatus("error");
      setLookupError(
        normalizeError(error, { operation: "look up guest order", scope: "customer-auth" })
          .userMessage
      );
    }
  };

  const submitForgotPassword = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setForgotStatus("loading");
    setForgotError("");

    try {
      await requestPasswordReset(forgotEmail.trim(), turnstile.token);
      setForgotStatus("sent");
    } catch (error) {
      setForgotStatus("error");
      setForgotError(
        normalizeError(error, { operation: "request password reset", scope: "customer-auth" })
          .userMessage
      );
    } finally {
      turnstile.reset();
    }
  };

  const submitResetPassword = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!resetToken) {
      setResetStatus("error");
      setResetError(t("account.resetInvalidToken"));
      return;
    }
    if (resetPasswordDraft !== resetConfirmDraft) {
      setResetStatus("error");
      setResetError(t("account.resetMismatch"));
      return;
    }

    setResetStatus("loading");
    setResetError("");

    try {
      await confirmPasswordReset({ token: resetToken, new_password: resetPasswordDraft });
      const payload = await fetchCustomerMe();
      setSession(payload);
      setRestoreStatus("idle");
      setResetPasswordDraft("");
      setResetConfirmDraft("");
      setResetStatus("idle");
      setShowPassword(false);
      onConsumeResetToken?.();
    } catch (error) {
      setResetStatus("error");
      setResetError(
        normalizeError(error, { operation: "reset password", scope: "customer-auth" }).userMessage
      );
    }
  };

  const submitLogin = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setAuthStatus("loading");
    setAuthError("");

    try {
      const input: CustomerLoginInput = { email: authForm.email, password: authForm.password };
      await loginCustomer(input, turnstile.token);
      const payload = await fetchCustomerMe();
      setSession(payload);
      setRestoreStatus("idle");
      setAuthForm(emptyCustomerAuthForm);
      setShowPassword(false);
      setAuthStatus("idle");
      onConsumeResetToken?.();
    } catch (error) {
      turnstile.reset();
      setAuthStatus("error");
      setAuthError(
        error instanceof ApiError && error.status === 401
          ? t("account.invalidCredentials")
          : normalizeError(error, { operation: "customer sign in", scope: "customer-auth" })
              .userMessage
      );
    }
  };

  const submitRegister = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setAuthStatus("loading");
    setAuthError("");

    try {
      await registerCustomer(authForm, turnstile.token);
      const payload = await fetchCustomerMe();
      setSession(payload);
      setRestoreStatus("idle");
      setAuthForm(emptyCustomerAuthForm);
      setShowPassword(false);
      setAuthStatus("idle");
      onConsumeResetToken?.();
    } catch (error) {
      turnstile.reset();
      setAuthStatus("error");
      setAuthError(
        normalizeError(error, { operation: "customer registration", scope: "customer-auth" })
          .userMessage
      );
    }
  };

  const handleLogout = async () => {
    isLoggingOutRef.current = true;
    try {
      await logoutCustomer();
    } catch {
      setCustomerAuthToken(null);
    } finally {
      isLoggingOutRef.current = false;
      setSession(null);
      setRestoreStatus("idle");
      setAuthView(resetToken ? "reset" : "login");
      setAuthForm(emptyCustomerAuthForm);
      setForgotEmail("");
      setAuthStatus("idle");
      setAuthError("");
      setShowPassword(false);
      setLookupEmail("");
      setLookupOrderIdDraft("");
      setLookupPayload(null);
      setLookupStatus("idle");
      setLookupError("");
      setPortalTab("transactions");
      setMembership(null);
      setMembershipStatus("idle");
      setBenefits(null);
      setBenefitsStatus("idle");
      setTransactions(null);
      setTransactionsStatus("idle");
      setTransactionsOffset(0);
      setCustomerSessions([]);
      setCustomerSessionsStatus("idle");
      setCustomerSessionsError("");
      setSessionActionId(null);
      setConfirmRevokeOthers(false);
      onLoggedOut?.();
    }
  };

  const revokeSession = async (sessionId: number) => {
    setSessionActionId(sessionId);
    setCustomerSessionsError("");

    try {
      await logoutCustomerSession(sessionId);
      setCustomerSessions((current) => current.filter((item) => item.id !== sessionId));
    } catch (error) {
      setCustomerSessionsError(
        normalizeError(error, { operation: "log out a device", scope: "customer-auth" }).userMessage
      );
    } finally {
      setSessionActionId(null);
    }
  };

  const revokeOtherSessions = async () => {
    setSessionActionId("others");
    setCustomerSessionsError("");

    try {
      await logoutCustomerOtherSessions();
      setCustomerSessions((current) => current.filter((item) => item.is_current));
      setConfirmRevokeOthers(false);
    } catch (error) {
      setCustomerSessionsError(
        normalizeError(error, { operation: "log out other devices", scope: "customer-auth" })
          .userMessage
      );
    } finally {
      setSessionActionId(null);
    }
  };

  const handleTabKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    let nextIndex: number | null = null;
    if (event.key === "ArrowRight") {
      nextIndex = (index + 1) % PORTAL_TABS.length;
    } else if (event.key === "ArrowLeft") {
      nextIndex = (index - 1 + PORTAL_TABS.length) % PORTAL_TABS.length;
    } else if (event.key === "Home") {
      nextIndex = 0;
    } else if (event.key === "End") {
      nextIndex = PORTAL_TABS.length - 1;
    }

    if (nextIndex === null) {
      return;
    }

    event.preventDefault();
    const nextTab = PORTAL_TABS[nextIndex];
    setConfirmRevokeOthers(false);
    setPortalTab(nextTab);
    tabRefs.current[nextTab]?.focus();
  };

  if (!open) {
    return null;
  }

  const close = () => {
    onClose();
  };

  const tabLabels: Record<AccountPortalTab, string> = {
    transactions: t("account.tab.transactions"),
    membership: t("account.tab.membership"),
    benefits: t("account.tab.benefits"),
    sessions: t("account.tab.sessions")
  };

  const sessionProfile = session?.profile ?? null;
  const sessionOrders = session
    ? [...session.orders].sort(
        (first, second) => Date.parse(second.created_at) - Date.parse(first.created_at)
      )
    : [];
  const membershipProfile = membership?.profile ?? null;
  const sessionLifetimeCents =
    membershipProfile?.lifetime_purchase_cents ??
    sessionProfile?.lifetime_purchase_cents ??
    sessionOrders.reduce((sum, order) => sum + order.subtotal_cents, 0);
  const sessionTotalOrders =
    membershipProfile?.total_orders ?? sessionProfile?.total_orders ?? sessionOrders.length;
  const sessionPointsBalance =
    membershipProfile?.points_balance ?? sessionProfile?.points_balance ?? 0;
  const sessionLastPurchaseAt =
    membershipProfile?.last_purchase_at ?? sessionProfile?.last_purchase_at ?? null;
  const membershipTierLabel =
    membershipProfile?.membership_tier ?? sessionProfile?.membership_tier ?? "Online Shopper";

  const tabId = (tab: AccountPortalTab) => `${baseId}-tab-${tab}`;
  const panelId = (tab: AccountPortalTab) => `${baseId}-panel-${tab}`;

  const authenticatedBody = session ? (
    <div className="account-content">
      <section className="account-hero">
        <p className="eyebrow">{t("account.memberLabel", { tier: membershipTierLabel })}</p>
        <h3>
          {membershipProfile?.customer_name ??
            sessionProfile?.customer_name ??
            session.account.display_name}
        </h3>
        <p>{session.account.email}</p>
      </section>

      <section className="account-stat-grid" aria-label={t("account.title")}>
        <div>
          <span>{t("account.stat.points")}</span>
          <strong>{sessionPointsBalance.toLocaleString(locale)}</strong>
        </div>
        <div>
          <span>{t("account.stat.lifetime")}</span>
          <strong>{currencyFromCents(sessionLifetimeCents)}</strong>
        </div>
        <div>
          <span>{t("account.stat.orders")}</span>
          <strong>{sessionTotalOrders.toLocaleString(locale)}</strong>
        </div>
        <div>
          <span>{t("account.stat.lastOrder")}</span>
          <strong>
            {sessionLastPurchaseAt
              ? formatAccountDate(sessionLastPurchaseAt, locale)
              : sessionOrders[0]
                ? formatAccountDate(sessionOrders[0].created_at, locale)
                : "—"}
          </strong>
        </div>
      </section>

      {copyError ? (
        <p className="cart-feedback" role="alert">
          {copyError}
        </p>
      ) : null}

      <div className="account-portal-tabs" role="tablist" aria-label={t("account.dialogLabel")}>
        {PORTAL_TABS.map((tab, index) => {
          const isActive = portalTab === tab;
          return (
            <button
              aria-controls={panelId(tab)}
              aria-selected={isActive}
              className={`text-link${isActive ? " active" : ""}`}
              id={tabId(tab)}
              key={tab}
              onClick={() => {
                setConfirmRevokeOthers(false);
                setPortalTab(tab);
              }}
              onKeyDown={(event) => handleTabKeyDown(event, index)}
              ref={(element) => {
                tabRefs.current[tab] = element;
              }}
              role="tab"
              tabIndex={isActive ? 0 : -1}
              type="button"
            >
              {tabLabels[tab]}
            </button>
          );
        })}
      </div>

      {portalTab === "transactions" ? (
        <section
          aria-labelledby={tabId("transactions")}
          className="account-section"
          id={panelId("transactions")}
          role="tabpanel"
          tabIndex={0}
        >
          <div className="account-section-head">
            <p className="eyebrow">{t("account.tab.transactions")}</p>
            <span className="status-pill">
              {(transactions ? transactions.total : sessionOrders.length).toLocaleString(locale)}
            </span>
          </div>

          {transactionsStatus === "loading" && !transactions ? (
            <p className="account-empty-note">{t("account.loadingTransactions")}</p>
          ) : transactionsStatus === "error" ? (
            <div className="account-retry-bar" role="alert">
              <p className="account-empty-note">{t("account.errorTransactions")}</p>
              <button
                className="outline-button"
                onClick={() => setTransactionsRetry((count) => count + 1)}
                type="button"
              >
                {t("account.retry")}
              </button>
            </div>
          ) : transactions && (transactions.transactions.length > 0 || transactionsOffset > 0) ? (
            <>
              {transactions.transactions.length > 0 ? (
                <div className="account-orders">
                  {transactions.transactions.map((transaction) => (
                    <article className="account-order" key={transaction.id}>
                      <div className="account-order-head">
                        <div>
                          <strong>{t("account.orderNumber", { id: transaction.id })}</strong>
                          <span>{formatAccountDate(transaction.created_at, locale)}</span>
                        </div>
                        <div className="account-order-total">
                          <strong>{currencyFromCents(transaction.total_cents)}</strong>
                          <span>{fulfillmentLabel(transaction.status)}</span>
                        </div>
                      </div>
                      <ul className="account-line-items">
                        {transaction.items.map((item, index) => (
                          <li key={`${transaction.id}-${index}-${item.product_name}`}>
                            <span>{item.product_name}</span>
                            <strong>
                              {item.quantity} &times; {currencyFromCents(item.unit_price_cents)}
                            </strong>
                          </li>
                        ))}
                      </ul>
                      {transaction.fulfillment_history.length > 0 ? (
                        <div
                          className="account-fulfillment-timeline"
                          aria-label={`${t("account.orderNumber", { id: transaction.id })} ${t("account.deliveryProgress")}`}
                        >
                          <strong>{t("account.deliveryProgress")}</strong>
                          <ol>
                            {transaction.fulfillment_history.map((event) => (
                              <li key={event.id}>
                                <span>
                                  {fulfillmentLabel(event.to_status as FulfillmentStatus)}
                                </span>
                                <small>
                                  {formatAccountDate(event.happened_at, locale)}
                                  {event.note ? ` — ${event.note}` : ""}
                                </small>
                              </li>
                            ))}
                          </ol>
                        </div>
                      ) : null}
                      {transaction.applied_offers.length > 0 ? (
                        <ul className="account-payment-list" aria-label={t("account.offerLabel")}>
                          {transaction.applied_offers.map((offer, index) => (
                            <li key={`${transaction.id}-offer-${index}`}>
                              <span>
                                {offer.code ? (
                                  <>
                                    <span>{offer.label} </span>
                                    <button
                                      aria-label={`${t("account.copyCode")}: ${offer.code}`}
                                      className="status-pill"
                                      onClick={() => void handleCopyVoucherCode(offer.code!)}
                                      type="button"
                                    >
                                      {copiedVoucherCode === offer.code
                                        ? `${offer.code} · ${t("account.copiedCode")}`
                                        : offer.code}
                                    </button>
                                  </>
                                ) : (
                                  offer.label
                                )}
                              </span>
                              <strong>-{currencyFromCents(offer.discount_cents)}</strong>
                            </li>
                          ))}
                        </ul>
                      ) : null}
                      {transaction.payments.length > 0 ? (
                        <ul
                          className="account-payment-list"
                          aria-label={t("account.paymentMethod")}
                        >
                          {transaction.payments.map((payment, index) => (
                            <li key={`${transaction.id}-payment-${index}`}>
                              <span>
                                {payment.reference?.trim()
                                  ? `${payment.method} · ${payment.reference}`
                                  : payment.method}
                              </span>
                              <strong>
                                {currencyFromCents(payment.amount_cents)} &middot; {payment.status}
                              </strong>
                            </li>
                          ))}
                        </ul>
                      ) : null}
                    </article>
                  ))}
                </div>
              ) : (
                <p className="account-empty-note">{t("account.noTransactions")}</p>
              )}
              <div className="account-pagination">
                <button
                  className="outline-button"
                  disabled={transactionsOffset === 0 || transactionsStatus === "loading"}
                  onClick={() =>
                    setTransactionsOffset((current) =>
                      Math.max(0, current - PORTAL_TRANSACTIONS_PAGE_SIZE)
                    )
                  }
                  type="button"
                >
                  {t("account.prevPage")}
                </button>
                <span>
                  {transactions.total === 0
                    ? "0 / 0"
                    : `${transactionsOffset + 1}-${Math.min(
                        transactionsOffset + PORTAL_TRANSACTIONS_PAGE_SIZE,
                        transactions.total
                      )} / ${transactions.total}`}
                </span>
                <button
                  className="outline-button"
                  disabled={
                    transactionsStatus === "loading" ||
                    transactionsOffset + PORTAL_TRANSACTIONS_PAGE_SIZE >= transactions.total
                  }
                  onClick={() =>
                    setTransactionsOffset((current) => current + PORTAL_TRANSACTIONS_PAGE_SIZE)
                  }
                  type="button"
                >
                  {t("account.nextPage")}
                </button>
              </div>
            </>
          ) : (
            <p className="account-empty-note">{t("account.noTransactions")}</p>
          )}
        </section>
      ) : null}

      {portalTab === "membership" ? (
        <section
          aria-labelledby={tabId("membership")}
          className="account-section"
          id={panelId("membership")}
          role="tabpanel"
          tabIndex={0}
        >
          {membershipStatus === "loading" && !membership ? (
            <p className="account-empty-note">{t("account.loadingMembership")}</p>
          ) : membershipStatus === "error" ? (
            <div className="account-retry-bar" role="alert">
              <p className="account-empty-note">{t("account.errorMembership")}</p>
              <button
                className="outline-button"
                onClick={() => setMembershipRetry((count) => count + 1)}
                type="button"
              >
                {t("account.retry")}
              </button>
            </div>
          ) : membershipStatus === "not-found" || !membership ? (
            <div className="membership-panel">
              <div className="membership-current">
                <p className="eyebrow">{t("account.membershipTier")}</p>
                <h3>{membershipTierLabel}</h3>
              </div>
              <p className="account-empty-note">{t("account.noTransactions")}</p>
            </div>
          ) : (
            <div className="membership-panel">
              <div className="membership-current">
                <p className="eyebrow">{t("account.membershipTier")}</p>
                <h3>{membership.current_tier?.name ?? membership.profile.membership_tier}</h3>
              </div>

              {membership.next_tier ? (
                <div className="membership-progress">
                  <div className="membership-progress-head">
                    <span>{t("account.tierProgress")}</span>
                    <span>
                      {t("account.nextTierLeft", {
                        amount: currencyFromCents(membership.next_tier.remaining_cents),
                        tier: membership.next_tier.name
                      })}
                    </span>
                  </div>
                  <div className="membership-progress-bar">
                    <div
                      className="membership-progress-fill"
                      style={{
                        width: `${
                          membership.next_tier.min_lifetime_purchase_cents > 0
                            ? Math.min(
                                100,
                                Math.max(
                                  0,
                                  ((membership.next_tier.min_lifetime_purchase_cents -
                                    membership.next_tier.remaining_cents) /
                                    membership.next_tier.min_lifetime_purchase_cents) *
                                    100
                                )
                              )
                            : 100
                        }%`
                      }}
                    />
                  </div>
                </div>
              ) : (
                <div className="membership-progress">
                  <span className="status-pill">{t("account.maxTierBadge")}</span>
                  <p className="account-empty-note">{t("account.topTierReached")}</p>
                </div>
              )}
            </div>
          )}
        </section>
      ) : null}

      {portalTab === "benefits" ? (
        <section
          aria-labelledby={tabId("benefits")}
          className="account-section"
          id={panelId("benefits")}
          role="tabpanel"
          tabIndex={0}
        >
          <div className="account-section-head">
            <p className="eyebrow">{t("account.availableOffers")}</p>
          </div>

          {publicOffers &&
          (publicOffers.vouchers.length > 0 || publicOffers.promotions.length > 0) ? (
            <div className="account-offer-list">
              {publicOffers.vouchers.map((voucher) => (
                <article className="account-offer-card" key={`voucher-${voucher.id}`}>
                  <div className="account-offer-card__meta">
                    <span className="account-offer-card__code">{voucher.code}</span>
                    <strong>{voucher.title}</strong>
                    {voucher.description ? <span>{voucher.description}</span> : null}
                    {voucher.minimum_subtotal_cents > 0 ? (
                      <span>
                        {t("account.minSpend", {
                          amount: currencyFromCents(voucher.minimum_subtotal_cents)
                        })}
                      </span>
                    ) : null}
                  </div>
                  <div className="account-offer-card__actions">
                    <button
                      className="outline-button"
                      onClick={() => void handleCopyVoucherCode(voucher.code)}
                      type="button"
                    >
                      {copiedVoucherCode === voucher.code
                        ? t("account.copiedCode")
                        : t("account.copyCode")}
                    </button>
                    {onApplyVoucher ? (
                      <button
                        className="solid-button"
                        onClick={() => onApplyVoucher(voucher.code)}
                        type="button"
                      >
                        {t("account.applyInCart")}
                      </button>
                    ) : null}
                  </div>
                </article>
              ))}
              {publicOffers.promotions.map((promotion) => (
                <article className="account-offer-card" key={`promo-${promotion.id}`}>
                  <div className="account-offer-card__meta">
                    <span className="account-offer-card__code">{promotion.label}</span>
                    <strong>{promotion.title}</strong>
                    {promotion.description ? <span>{promotion.description}</span> : null}
                    {promotion.minimum_subtotal_cents > 0 ? (
                      <span>
                        {t("account.minSpend", {
                          amount: currencyFromCents(promotion.minimum_subtotal_cents)
                        })}
                      </span>
                    ) : null}
                  </div>
                  {onGrabPromotion ? (
                    <div className="account-offer-card__actions">
                      <button
                        className="outline-button"
                        onClick={() => onGrabPromotion(promotion.id)}
                        type="button"
                      >
                        {t("shop.offers.grabPromo")}
                      </button>
                    </div>
                  ) : null}
                </article>
              ))}
            </div>
          ) : (
            <p className="account-empty-note">{t("account.noActiveOffers")}</p>
          )}

          <div className="account-section-head">
            <p className="eyebrow">{t("account.tierLadder")}</p>
          </div>

          {benefitsStatus === "loading" && !benefits ? (
            <p className="account-empty-note">{t("account.loadingBenefits")}</p>
          ) : benefitsStatus === "error" ? (
            <div className="account-retry-bar" role="alert">
              <p className="account-empty-note">{t("account.errorBenefits")}</p>
              <button
                className="outline-button"
                onClick={() => setBenefitsRetry((count) => count + 1)}
                type="button"
              >
                {t("account.retry")}
              </button>
            </div>
          ) : benefits && benefits.tiers.length > 0 ? (
            <div className="benefit-tier-list">
              {benefits.tiers.map((tier) => {
                const isCurrentTier =
                  benefits.current_tier?.toLowerCase() === tier.name.toLowerCase();
                return (
                  <article
                    className={`benefit-tier${isCurrentTier ? " current" : ""}`}
                    key={tier.name}
                  >
                    <div className="benefit-tier-head">
                      <h4>{tier.name}</h4>
                      {isCurrentTier ? (
                        <span className="status-pill">{t("account.currentTierBadge")}</span>
                      ) : null}
                    </div>
                    {tier.min_lifetime_purchase_cents > 0 ? (
                      <span className="account-field-hint">
                        {t("account.minSpend", {
                          amount: currencyFromCents(tier.min_lifetime_purchase_cents)
                        })}
                      </span>
                    ) : null}
                    <ul className="benefit-list">
                      {tier.benefits.map((benefit) => (
                        <li key={`${tier.name}-${benefit.title}`}>
                          <strong>{benefit.title}</strong>
                          {benefit.description ? <span>{benefit.description}</span> : null}
                        </li>
                      ))}
                    </ul>
                  </article>
                );
              })}
            </div>
          ) : (
            <p className="account-empty-note">{t("account.noMembershipTiers")}</p>
          )}
        </section>
      ) : null}

      {portalTab === "sessions" ? (
        <section
          aria-labelledby={tabId("sessions")}
          className="account-section"
          id={panelId("sessions")}
          role="tabpanel"
          tabIndex={0}
        >
          <div className="account-section-head">
            <div>
              <p className="eyebrow">{t("account.tab.sessions")}</p>
              <p className="account-empty-note">{t("account.sessionsHint")}</p>
            </div>
            {customerSessions.some((item) => !item.is_current) ? (
              <button
                className="text-link"
                disabled={sessionActionId !== null || confirmRevokeOthers}
                onClick={() => setConfirmRevokeOthers(true)}
                type="button"
              >
                {t("account.revokeOthers")}
              </button>
            ) : null}
          </div>

          {confirmRevokeOthers ? (
            <div
              aria-label={t("account.confirmRevokeTitle")}
              className="account-confirm-bar"
              role="alertdialog"
            >
              <span>{t("account.confirmRevokeTitle")}</span>
              <div className="account-confirm-bar__actions">
                <button
                  className="outline-button"
                  disabled={sessionActionId !== null}
                  onClick={() => setConfirmRevokeOthers(false)}
                  type="button"
                >
                  {t("account.cancel")}
                </button>
                <button
                  className="solid-button"
                  disabled={sessionActionId !== null}
                  onClick={() => void revokeOtherSessions()}
                  type="button"
                >
                  {sessionActionId === "others"
                    ? t("account.revoking")
                    : t("account.confirmRevokeAction")}
                </button>
              </div>
            </div>
          ) : null}

          {customerSessionsError && customerSessionsStatus !== "error" ? (
            <p className="cart-feedback" role="alert">
              {customerSessionsError}
            </p>
          ) : null}

          {customerSessionsStatus === "loading" ? (
            <p className="account-empty-note">{t("account.loadingSessions")}</p>
          ) : customerSessionsStatus === "error" ? (
            <div className="account-retry-bar" role="alert">
              <p className="account-empty-note">
                {customerSessionsError || t("account.errorSessions")}
              </p>
              <button
                className="outline-button"
                onClick={() => setSessionsRetry((count) => count + 1)}
                type="button"
              >
                {t("account.retry")}
              </button>
            </div>
          ) : customerSessions.length === 0 ? (
            <p className="account-empty-note">{t("account.noSessions")}</p>
          ) : (
            <div className="customer-session-list">
              {customerSessions.map((item) => (
                <article className="customer-session" key={item.id}>
                  <div>
                    <strong>
                      {customerSessionDeviceLabel(item.user_agent, t("account.unknownDevice"))}
                    </strong>
                    <span>
                      {item.is_current
                        ? t("account.currentDevice")
                        : t("account.lastSeen", {
                            time: formatRelativeTimeLocalized(item.last_seen_at, locale)
                          })}
                    </span>
                  </div>
                  {item.is_current ? (
                    <span className="status-pill">{t("account.currentDevice")}</span>
                  ) : (
                    <button
                      className="outline-button"
                      disabled={sessionActionId !== null}
                      onClick={() => void revokeSession(item.id)}
                      type="button"
                    >
                      {sessionActionId === item.id
                        ? t("account.revoking")
                        : t("account.revokeSession")}
                    </button>
                  )}
                </article>
              ))}
            </div>
          )}
        </section>
      ) : null}

      <button className="outline-button" onClick={() => void handleLogout()} type="button">
        {t("account.signOut")}
      </button>
    </div>
  ) : null;

  const registerPasswordHintId = `${baseId}-register-password-hint`;
  const authTabId = (tab: AccountAuthTab) => `${baseId}-auth-tab-${tab}`;
  const authPanelId = (tab: AccountAuthTab) => `${baseId}-auth-panel-${tab}`;
  const selectAuthTab = (tab: AccountAuthTab, focusTab = false) => {
    onConsumeResetToken?.();
    setAuthView(tab);
    setShowPassword(false);
    setAuthStatus("idle");
    setAuthError("");
    if (focusTab) {
      window.requestAnimationFrame(() => {
        authTabRefs.current[tab]?.focus();
      });
    }
  };
  const onAuthTabKeyDown = (event: KeyboardEvent<HTMLButtonElement>, current: AccountAuthTab) => {
    const index = AUTH_TABS.indexOf(current);
    if (event.key === "ArrowRight") {
      event.preventDefault();
      selectAuthTab(AUTH_TABS[(index + 1) % AUTH_TABS.length], true);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      selectAuthTab(AUTH_TABS[(index - 1 + AUTH_TABS.length) % AUTH_TABS.length], true);
    } else if (event.key === "Home") {
      event.preventDefault();
      selectAuthTab(AUTH_TABS[0], true);
    } else if (event.key === "End") {
      event.preventDefault();
      selectAuthTab(AUTH_TABS[AUTH_TABS.length - 1], true);
    }
  };
  const isTabAuthView = authView === "login" || authView === "register" || authView === "lookup";

  return (
    <div className="cart-overlay">
      <div className="cart-scrim" aria-hidden="true" onClick={close} />
      <aside
        aria-label={t("account.dialogLabel")}
        aria-modal="true"
        className="cart-drawer account-drawer"
        ref={drawerRef}
        role="dialog"
        tabIndex={-1}
      >
        <header className="cart-drawer-head">
          <h2>{t("account.title")}</h2>
          <button
            aria-label={t("account.close")}
            className="cart-close"
            onClick={close}
            type="button"
          >
            &times;
          </button>
        </header>

        <div className="cart-drawer-body">
          {isRestoringSession && !authViewOnReset ? (
            <div className="account-restoring" role="status">
              {t("account.restoring")}
            </div>
          ) : session && !authViewOnReset ? (
            authenticatedBody
          ) : (
            <>
              <div
                className="account-auth-tabs"
                role="tablist"
                aria-label={t("account.dialogLabel")}
              >
                {AUTH_TABS.map((tab) => {
                  const isSelected = authView === tab;
                  const label =
                    tab === "login"
                      ? t("account.signIn")
                      : tab === "register"
                        ? t("account.register")
                        : t("account.lookupTab");
                  return (
                    <button
                      aria-controls={authPanelId(tab)}
                      aria-selected={isSelected}
                      className={`text-link${isSelected ? " active" : ""}`}
                      id={authTabId(tab)}
                      key={tab}
                      onClick={() => selectAuthTab(tab)}
                      onKeyDown={(event) => onAuthTabKeyDown(event, tab)}
                      ref={(node) => {
                        authTabRefs.current[tab] = node;
                      }}
                      role="tab"
                      tabIndex={isSelected || (!isTabAuthView && tab === "login") ? 0 : -1}
                      type="button"
                    >
                      {label}
                    </button>
                  );
                })}
              </div>

              {authView === "login" ? (
                <form
                  aria-labelledby={authTabId("login")}
                  className="account-lookup-form"
                  id={authPanelId("login")}
                  onSubmit={(event) => void submitLogin(event)}
                  role="tabpanel"
                  tabIndex={0}
                >
                  <label>
                    <span>{t("account.email")}</span>
                    <input
                      autoComplete="email"
                      onChange={(event) =>
                        setAuthForm((current) => ({ ...current, email: event.target.value }))
                      }
                      placeholder="you@example.com"
                      required
                      type="email"
                      value={authForm.email}
                    />
                  </label>
                  <label>
                    <span>{t("account.password")}</span>
                    <div className="account-password-wrap">
                      <input
                        autoComplete="current-password"
                        onChange={(event) =>
                          setAuthForm((current) => ({ ...current, password: event.target.value }))
                        }
                        required
                        type={showPassword ? "text" : "password"}
                        value={authForm.password}
                      />
                      <button
                        aria-label={
                          showPassword ? t("account.hidePassword") : t("account.showPassword")
                        }
                        aria-pressed={showPassword}
                        className="account-password-toggle"
                        onClick={() => setShowPassword((current) => !current)}
                        type="button"
                      >
                        {showPassword ? t("account.hidePassword") : t("account.showPassword")}
                      </button>
                    </div>
                  </label>
                  <div className="account-auth-aux">
                    <button
                      className="text-link account-forgot-link"
                      onClick={() => {
                        setForgotEmail(authForm.email.trim() || customerAccountEmail.trim());
                        setForgotStatus("idle");
                        setForgotError("");
                        setAuthView("forgot");
                      }}
                      type="button"
                    >
                      {t("account.forgotLink")}
                    </button>
                  </div>
                  <TurnstileSlot turnstile={turnstile} />
                  <button
                    className="solid-button"
                    disabled={
                      authStatus === "loading" || (turnstile.isConfigured && !turnstile.token)
                    }
                    type="submit"
                  >
                    {authStatus === "loading" ? t("account.signingIn") : t("account.signIn")}
                  </button>
                  {authStatus === "error" ? (
                    <p className="cart-feedback" role="alert">
                      {authError}
                    </p>
                  ) : null}
                </form>
              ) : authView === "register" ? (
                <form
                  aria-labelledby={authTabId("register")}
                  className="account-lookup-form"
                  id={authPanelId("register")}
                  onSubmit={(event) => void submitRegister(event)}
                  role="tabpanel"
                  tabIndex={0}
                >
                  <label>
                    <span>{t("account.displayName")}</span>
                    <input
                      autoComplete="name"
                      onChange={(event) =>
                        setAuthForm((current) => ({
                          ...current,
                          display_name: event.target.value
                        }))
                      }
                      placeholder={t("account.displayNamePlaceholder")}
                      required
                      type="text"
                      value={authForm.display_name}
                    />
                  </label>
                  <label>
                    <span>{t("account.email")}</span>
                    <input
                      autoComplete="email"
                      onChange={(event) =>
                        setAuthForm((current) => ({ ...current, email: event.target.value }))
                      }
                      placeholder="you@example.com"
                      required
                      type="email"
                      value={authForm.email}
                    />
                  </label>
                  <label>
                    <span>{t("account.password")}</span>
                    <div className="account-password-wrap">
                      <input
                        aria-describedby={registerPasswordHintId}
                        autoComplete="new-password"
                        minLength={8}
                        onChange={(event) =>
                          setAuthForm((current) => ({ ...current, password: event.target.value }))
                        }
                        required
                        type={showPassword ? "text" : "password"}
                        value={authForm.password}
                      />
                      <button
                        aria-label={
                          showPassword ? t("account.hidePassword") : t("account.showPassword")
                        }
                        aria-pressed={showPassword}
                        className="account-password-toggle"
                        onClick={() => setShowPassword((current) => !current)}
                        type="button"
                      >
                        {showPassword ? t("account.hidePassword") : t("account.showPassword")}
                      </button>
                    </div>
                    <small className="account-field-hint" id={registerPasswordHintId}>
                      {t("account.passwordHint")}
                    </small>
                  </label>
                  <TurnstileSlot turnstile={turnstile} />
                  <button
                    className="solid-button"
                    disabled={
                      authStatus === "loading" || (turnstile.isConfigured && !turnstile.token)
                    }
                    type="submit"
                  >
                    {authStatus === "loading"
                      ? t("account.creatingAccount")
                      : t("account.createAccount")}
                  </button>
                  {authStatus === "error" ? (
                    <p className="cart-feedback" role="alert">
                      {authError}
                    </p>
                  ) : null}
                </form>
              ) : authView === "lookup" ? (
                <div
                  aria-labelledby={authTabId("lookup")}
                  className="account-lookup-panel"
                  id={authPanelId("lookup")}
                  role="tabpanel"
                  tabIndex={0}
                >
                  <p className="account-field-hint">{t("account.lookupHint")}</p>
                  <form
                    className="account-lookup-form"
                    onSubmit={(event) => void submitLookup(event)}
                  >
                    <label>
                      <span>{t("account.email")}</span>
                      <input
                        autoComplete="email"
                        onChange={(event) => setLookupEmail(event.target.value)}
                        placeholder="you@example.com"
                        required
                        type="email"
                        value={lookupEmail}
                      />
                    </label>
                    <label>
                      <span>{t("account.lookupOrderId")}</span>
                      <input
                        inputMode="numeric"
                        onChange={(event) => setLookupOrderIdDraft(event.target.value)}
                        placeholder={t("account.lookupOrderPlaceholder")}
                        required
                        type="text"
                        value={lookupOrderIdDraft}
                      />
                    </label>
                    <button
                      className="solid-button"
                      disabled={lookupStatus === "loading"}
                      type="submit"
                    >
                      {lookupStatus === "loading"
                        ? t("account.lookupSearching")
                        : t("account.lookupSubmit")}
                    </button>
                  </form>
                  {lookupStatus === "error" ? (
                    <p className="cart-feedback" role="alert">
                      {lookupError}
                    </p>
                  ) : null}
                  {lookupStatus === "not-found" ? (
                    <p className="account-empty-note" role="status">
                      {t("account.lookupEmpty")}
                    </p>
                  ) : null}
                  {lookupStatus === "success" &&
                  lookupPayload &&
                  lookupPayload.orders.length > 0 ? (
                    <div className="account-lookup-result" role="region" aria-live="polite">
                      {lookupPayload.orders.map((order) => (
                        <article className="account-transaction-card" key={order.id}>
                          <div className="account-transaction-head">
                            <strong>#{order.id}</strong>
                            <span className="status-pill">
                              {fulfillmentLabel(order.fulfillment_status as FulfillmentStatus)}
                            </span>
                          </div>
                          <div className="account-transaction-meta">
                            <span>{formatAccountDate(order.created_at, locale)}</span>
                            <strong>
                              {currencyFromCents(order.total_cents ?? order.subtotal_cents)}
                            </strong>
                          </div>
                          {order.items.length > 0 ? (
                            <ul className="account-lookup-items">
                              {order.items.map((item, idx) => (
                                <li key={`${order.id}-${item.product_name}-${idx}`}>
                                  <span>
                                    {item.quantity} &times; {item.product_name}
                                  </span>
                                  <span>
                                    {currencyFromCents(item.unit_price_cents * item.quantity)}
                                  </span>
                                </li>
                              ))}
                            </ul>
                          ) : null}
                        </article>
                      ))}
                      <button
                        className="outline-button"
                        onClick={() => {
                          setAuthForm((current) => ({
                            ...current,
                            email: lookupEmail.trim() || current.email
                          }));
                          selectAuthTab("register", true);
                        }}
                        type="button"
                      >
                        {t("account.lookupCreateAccount")}
                      </button>
                    </div>
                  ) : null}
                </div>
              ) : authView === "forgot" ? (
                <div className="account-lookup-panel">
                  <button
                    className="text-link account-back-link"
                    onClick={() => selectAuthTab("login", true)}
                    type="button"
                  >
                    &larr; {t("account.backToSignIn")}
                  </button>
                  <p className="account-field-hint">{t("account.forgotBody")}</p>
                  <form
                    className="account-lookup-form"
                    onSubmit={(event) => void submitForgotPassword(event)}
                  >
                    <label>
                      <span>{t("account.email")}</span>
                      <input
                        autoComplete="email"
                        onChange={(event) => setForgotEmail(event.target.value)}
                        placeholder="you@example.com"
                        required
                        type="email"
                        value={forgotEmail}
                      />
                    </label>
                    <TurnstileSlot turnstile={turnstile} />
                    <button
                      className="solid-button"
                      disabled={
                        forgotStatus === "loading" || (turnstile.isConfigured && !turnstile.token)
                      }
                      type="submit"
                    >
                      {forgotStatus === "loading"
                        ? t("account.forgotSending")
                        : t("account.forgotSubmit")}
                    </button>
                  </form>
                  {forgotStatus === "sent" ? (
                    <p className="account-empty-note" role="status">
                      {t("account.forgotSent")}
                    </p>
                  ) : null}
                  {forgotStatus === "error" ? (
                    <p className="cart-feedback" role="alert">
                      {forgotError}
                    </p>
                  ) : null}
                </div>
              ) : (
                <div className="account-lookup-panel">
                  <button
                    className="text-link account-back-link"
                    onClick={() => {
                      onConsumeResetToken?.();
                      selectAuthTab("login", true);
                    }}
                    type="button"
                  >
                    &larr; {t("account.backToSignIn")}
                  </button>
                  <p className="account-field-hint">{t("account.resetTitle")}</p>
                  <form
                    className="account-lookup-form"
                    onSubmit={(event) => void submitResetPassword(event)}
                  >
                    <label>
                      <span>{t("account.resetNewPassword")}</span>
                      <input
                        autoComplete="new-password"
                        minLength={8}
                        onChange={(event) => setResetPasswordDraft(event.target.value)}
                        required
                        type="password"
                        value={resetPasswordDraft}
                      />
                    </label>
                    <label>
                      <span>{t("account.resetConfirmPassword")}</span>
                      <input
                        autoComplete="new-password"
                        minLength={8}
                        onChange={(event) => setResetConfirmDraft(event.target.value)}
                        required
                        type="password"
                        value={resetConfirmDraft}
                      />
                    </label>
                    <button
                      className="solid-button"
                      disabled={resetStatus === "loading"}
                      type="submit"
                    >
                      {resetStatus === "loading"
                        ? t("account.resetSaving")
                        : t("account.resetSubmit")}
                    </button>
                  </form>
                  {resetStatus === "error" ? (
                    <p className="cart-feedback" role="alert">
                      {resetError}
                    </p>
                  ) : null}
                </div>
              )}
            </>
          )}
        </div>
      </aside>
    </div>
  );
}
