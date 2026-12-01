import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import "@fontsource/space-grotesk/400.css";
import "@fontsource/space-grotesk/500.css";
import "@fontsource/space-grotesk/600.css";
import "@fontsource/space-grotesk/700.css";
import "./App.css";
import "./SettingsPage.css";
import App from "./App";
import SettingsPage from "./SettingsPage";

// Send any uncaught error (including failed Rust calls) to dock.log.
const logError = (msg: unknown) => invoke("log_message", { message: String(msg) }).catch(() => {});
window.addEventListener("error", (e) => logError(`${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => logError(`unhandled: ${e.reason}`));

// Both windows load this page; the settings window is the one labelled "settings".
const isSettings = getCurrentWindow().label === "settings";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{isSettings ? <SettingsPage /> : <App />}</React.StrictMode>,
);
