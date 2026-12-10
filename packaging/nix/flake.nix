# Flake Nix pour Auris — empaquette le binaire de release (comme la formule Homebrew).
# Usage :
#   nix run github:mjcc30/auris/packaging/nix#auris -- serve --port 3000   (non, voir ci-dessous)
#   nix build ./packaging/nix#auris
#   nix run ./packaging/nix#auris -- serve --port 3000
# Avant la v1.0.0 le seul canal publié est la prerelease `nightly` (tag = "nightly").
# Version/tag/sha256 mis à jour par packaging/nix/update-nix.py à chaque release,
# et re-épingle automatiquement par nightly.yml à chaque build nightly.
{
  description = "Auris — lecteur audiophile style Volumio (binaire de release)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      version = "0.9.0";
      # Release GitHub dont le binaire est téléchargé : "nightly" avant la v1.0.0, "vX.Y.Z" ensuite.
      tag = "nightly";
      assets = {
        x86_64-linux = {
          file = "auris-x86_64-unknown-linux-gnu.tar.gz";
          sha256 = "f374ff7b48782ededb887b3c37d8e715133c097c967f2e67ab115c7f019595d0";
        };
        aarch64-linux = {
          file = "auris-aarch64-unknown-linux-gnu.tar.gz";
          sha256 = "bf754a3b8c57d512f8dd409c7b358d76f300493fa342f52c78d2807d9682ebc5";
        };
        aarch64-darwin = {
          file = "auris-aarch64-apple-darwin.tar.gz";
          sha256 = "ae9d493fa0f55f2dc1cf16ce22a866cebc39486812c7eca2ea527a7addb84aaa";
        };
      };
      systems = builtins.attrNames assets;
      mk =
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          asset = assets.${system};
        in
        pkgs.stdenv.mkDerivation {
          pname = "auris";
          inherit version;
          src = pkgs.fetchurl {
            url = "https://github.com/mjcc30/auris/releases/download/${tag}/${asset.file}";
            inherit (asset) sha256;
          };
          nativeBuildInputs = pkgs.lib.optionals pkgs.stdenv.isLinux [ pkgs.autoPatchelfHook ];
          buildInputs = pkgs.lib.optionals pkgs.stdenv.isLinux [
            pkgs.alsa-lib
            pkgs.openssl
            pkgs.stdenv.cc.cc.lib # libgcc_s.so.1 (requis par autoPatchelfHook)
          ];
          sourceRoot = ".";
          installPhase = ''
            runHook preInstall
            install -Dm755 auris "$out/bin/auris"
            runHook postInstall
          '';
          meta = with pkgs.lib; {
            description = "Lecteur audiophile style Volumio (gapless, DSD/DoP, radios, multiroom)";
            homepage = "https://auris.audio";
            license = licenses.agpl3Only;
            platforms = platforms.linux ++ platforms.darwin;
            mainProgram = "auris";
          };
        };
    in
    {
      packages = nixpkgs.lib.genAttrs systems (s: {
        auris = mk s;
        default = mk s;
      });
      apps = nixpkgs.lib.genAttrs systems (s: {
        auris = {
          type = "app";
          program = "${self.packages.${s}.auris}/bin/auris";
        };
        default = self.apps.${s}.auris;
      });
    };
}
