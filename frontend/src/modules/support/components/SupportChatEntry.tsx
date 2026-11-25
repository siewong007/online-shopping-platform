import { lazy, Suspense, useState } from "react";

import { useI18n } from "../../../i18n/LanguageContext";
import { getSupportAuthToken } from "../../../shared/api/http";

const preloadSupportChatWidget = () => import("./SupportChatWidget");

const SupportChatWidget = lazy(() =>
  preloadSupportChatWidget().then((m) => ({ default: m.SupportChatWidget }))
);

type SupportChatEntryProps = {
  customerAuthVersion?: number;
  customerEmail: string;
  isSuppressed?: boolean;
};

export function SupportChatEntry({
  customerAuthVersion = 0,
  customerEmail,
  isSuppressed = false
}: SupportChatEntryProps) {
  const { t } = useI18n();
  const [activated, setActivated] = useState(() => Boolean(getSupportAuthToken()));
  const [openOnMount, setOpenOnMount] = useState(false);

  if (activated) {
    return (
      <Suspense fallback={null}>
        <SupportChatWidget
          customerAuthVersion={customerAuthVersion}
          customerEmail={customerEmail}
          defaultOpen={openOnMount}
          isSuppressed={isSuppressed}
        />
      </Suspense>
    );
  }

  if (isSuppressed && !activated) {
    return null;
  }

  return (
    <div className="support-chat-widget">
      <button
        aria-controls="guest-support-chat"
        aria-expanded={false}
        aria-label={t("support.launcher")}
        className="support-chat-launcher"
        data-testid="support-chat-launcher"
        onClick={() => {
          setOpenOnMount(true);
          setActivated(true);
        }}
        onFocus={() => void preloadSupportChatWidget()}
        onMouseEnter={() => void preloadSupportChatWidget()}
        type="button"
      >
        <span aria-hidden="true" className="support-chat-launcher__icon">
          ◌
        </span>
        <span>{t("support.launcher")}</span>
      </button>
    </div>
  );
}
