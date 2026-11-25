import React from "react";
import ReactDOM from "react-dom/client";

import App from "./App";
import { viewFromPath } from "./app/routing";
import { LanguageProvider } from "./i18n/LanguageContext";
import { ensureRouteFonts } from "./shared/fonts";
import { AppErrorBoundary, NotificationProvider } from "./shared/notifications";
import "./styles.css";

ensureRouteFonts(viewFromPath(window.location.pathname) === "landing" ? "landing" : "app");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <NotificationProvider>
      <AppErrorBoundary>
        <LanguageProvider>
          <App />
        </LanguageProvider>
      </AppErrorBoundary>
    </NotificationProvider>
  </React.StrictMode>
);
