# Flake Nix pour Auris — empaquette le binaire de release (comme la formule Homebrew).
# Usage :
#   nix run 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris' -- serve --port 3000
#   nix build ./packaging/nix#auris
#   nix run ./packaging/nix#auris -- serve --port 3000
# Avant la v1.0.0 le seul canal publié est la prerelease `nightly` (tag = "nightly").
# Version/tag/sha256 mis à jour par packaging/nix/update-nix.py à chaque release,
# et re-épinglé par nightly.yml à chaque build nightly sur la branche nix-nightly (#649).
{
  description = "Auris — lecteur audiophile style Volumio (binaire de release)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      version = "0.9.2";
      # Release GitHub dont le binaire est téléchargé : "nightly" avant la v1.0.0, "vX.Y.Z" ensuite.
      tag = "nightly";
      assets = {
        x86_64-linux = {
          file = "auris-x86_64-unknown-linux-gnu.tar.gz";
          sha256 = "c41b3c7a4f95cfc2fd52563aec674fe3d9c063ff3c20fa5e6946c1452d3bd25c";
        };
        aarch64-linux = {
          file = "auris-aarch64-unknown-linux-gnu.tar.gz";
          sha256 = "8a95daea8c7cfffd0c67cbd0ffa21cf44a6e040fcd64af16e268ed9fa96e844a";
        };
        aarch64-darwin = {
          file = "auris-aarch64-apple-darwin.tar.gz";
          sha256 = "a97493dcc0b25dcd8ef73acce91dec8eac6b75489698772b9cf9a7506893253c";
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
