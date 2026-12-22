import { useSyncExternalStore } from "react";
import { Icon } from "../Icon";
import { t } from "../i18n";
import {
  dismissInstall,
  homeScreenPlatform,
  installDismissed,
  installLine,
  installReady,
  promptInstall,
  runsInstalled,
  subscribeInstall,
} from "../pwaInstall";

/** Install state of this browser, shared by the line and its Settings entry. */
export function useInstall() {
  const ready = useSyncExternalStore(subscribeInstall, installReady, installReady);
  const dismissed = useSyncExternalStore(subscribeInstall, installDismissed, installDismissed);
  return { ready, dismissed, platform: homeScreenPlatform(), installed: runsInstalled() };
}

/** iOS has no install prompt: say which buttons to tap. */
export function IosInstallSteps() {
  const [before, after] = t("Pour installer Auris, touchez {icon} Partager, puis « Sur l'écran d'accueil ».").split("{icon}");
  return <>{before}<Icon name="share-ios" size={16} className="install-share" />{after}</>;
}

export function AddToHomeButton() {
  return <button className="btn sm" onClick={promptInstall}>{t("Ajouter")}</button>;
}

/** One line under the header (#898), on phones only, closed for good with its X. */
export function InstallLine() {
  const line = installLine(useInstall());
  if (!line) return null;
  return (
    <section className="install-line" aria-label={t("Installer l'app")}>
      <p>{line === "ios" ? <IosInstallSteps /> : t("Ajoutez Auris à votre écran d'accueil.")}</p>
      {line === "android" && <AddToHomeButton />}
      <button className="icon-btn" aria-label={t("Fermer")} title={t("Fermer")} onClick={dismissInstall}><Icon name="close" size={18} /></button>
    </section>
  );
}
