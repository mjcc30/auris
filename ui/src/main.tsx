import React from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { isDemo } from "./demo";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

// PWA installable (#95) : service worker uniquement en build de production.
// #480 : jamais en mode démo (preview Pages statique, le SW mettrait en cache
// des réponses /api/* 404 de Pages et polluerait la preview).
if (import.meta.env.PROD && !isDemo() && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    navigator.serviceWorker.register("/sw.js", { updateViaCache: "none" }).catch(() => {});
  });
}
