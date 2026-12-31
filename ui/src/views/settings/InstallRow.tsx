import { AddToHomeButton, IosInstallSteps, useInstall } from "../../components/InstallLine";
import { t } from "../../i18n";
import { offerInstallAgain } from "../../pwaInstall";
import { SetRow } from "./primitives";
import type { Say } from "../../components/Toast";

/** Settings > System: install the app, or bring back the closed line (#898). */
export function InstallRow({ say }: { say: Say }) {
  const { ready, dismissed, platform, installed } = useInstall();
  if (installed) return null;
  const desc = platform === "ios" ? <IosInstallSteps />
    : ready ? t("Auris s'ouvre dans sa propre fenêtre, sans la barre du navigateur.")
    : platform === "android" ? t("Ouvrez le menu du navigateur, puis « Ajouter à l'écran d'accueil ».")
    : t("Sur un téléphone, ouvrez Auris dans le navigateur pour l'ajouter à l'écran d'accueil.");
  return (
    <SetRow label={t("Installer l'app")} desc={desc}>
      {ready && <AddToHomeButton />}
      {platform && dismissed && (
        <button className="btn ghost sm" onClick={() => { offerInstallAgain(); say(t("Auris proposera de nouveau l'installation en haut de l'écran.")); }}>
          {t("Proposer à nouveau")}
        </button>
      )}
    </SetRow>
  );
}
