import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import "@fontsource/space-grotesk/400.css";
import "@fontsource/space-grotesk/500.css";
import "@fontsource/space-grotesk/600.css";
import "@fontsource/space-grotesk/700.css";
// Fonts used by particular themes (Tactical, Terminal, and the Vinyl/Coffee clocks).
import "@fontsource/rajdhani/500.css";
import "@fontsource/rajdhani/600.css";
import "@fontsource/rajdhani/700.css";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/700.css";
import "@fontsource/fraunces/600.css";
import "@fontsource/fraunces/700.css";
import "./App.css";
import "./SettingsPage.css";
import App from "./App";
import SettingsPage from "./SettingsPage";
import { GamePill } from "./gaming";

// Send any uncaught error (including failed Rust calls) to dock.log.
const logError = (msg: unknown) => invoke("log_message", { message: String(msg) }).catch(() => {});
window.addEventListener("error", (e) => logError(`${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => logError(`unhandled: ${e.reason}`));

// Every window loads this page and shows the part its label asks for.
const label = getCurrentWindow().label;
const page = label === "settings" ? <SettingsPage /> : label === "gamepill" ? <GamePill /> : <App />;

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<React.StrictMode>{page}</React.StrictMode>);
