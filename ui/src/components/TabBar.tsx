import { Icon } from "../Icon";

import { t } from "../i18n";

import type { View } from "../views/types";

/// Bottom tab bar façon Volumio Nova (#428) : affichée sous 880px à la place
/// du rail (le hamburger reste disponible entre 880 et 1024px). 5 onglets,
/// l'actif est en accent avec aria-current="page".

export function TabBar({ view, setView }: { view: View; setView: (v: View) => void }) {
  const tabs: [View, string, string][] = [
    ["home", t("Accueil"), "home"],
    ["library", t("Bibliothèque"), "note"],
    ["browse", t("Parcourir"), "folder"],
    ["queue", t("File d'attente"), "queue"],
    ["settings", t("Réglages"), "gear"],
  ];
  return (
    <nav className="tabbar" aria-label={t("Navigation principale")}>
      {tabs.map(([v, label, icon]) => (
        <button key={v} className={`tab-item${view === v ? " active" : ""}`} aria-current={view === v ? "page" : undefined}
          onClick={() => setView(v)}>
          <Icon name={icon} size={22} /><span>{label}</span>
        </button>
      ))}
    </nav>
  );
}
