# corbeille

Binaire Rust de gestion de corbeille macOS.

## Commandes

```bash
corbeille
corbeille list
corbeille list --json
corbeille delete <fichier|dossier> [...]
corbeille purge --yes
corbeille completions zsh >| ~/.dotfiles/core-system/shell/zsh/completions/_corbeille
corbeille --open-settings list
```

## Principes actuels

- Suppression: via `/usr/bin/trash` (sans sudo).
- Metadata d'origine: stockee dans `~/.state/corbeille/index.json` (ou `$XDG_STATE_HOME/corbeille/index.json`).
- Vidage global: `purge --yes` (toute la corbeille, destructif).
- Garde-fou `sudo`: `corbeille delete` refuse l'execution root et explique le fallback attendu.
- Pre-check permissions: le binaire verifie l'acces a `~/.Trash` avant execution.
- Si macOS bloque l'acces (TCC), message actionnable avec guidance Full Disk Access.
- `--open-settings` tente d'ouvrir directement les Reglages macOS (Privacy / Full Disk Access).

## Positionnement avec `rm`

- Ce binaire n'intercepte pas `rm`.
- La suppression quotidienne reste l'alias officiel vers `/usr/bin/trash`.
- En mode admin, le flux explicite reste `sudo rm ...` (pas de routage automatique vers `corbeille`).

## Mode TUI

Le mode `corbeille` (sans argument) fournit:

- vue tabulaire de la corbeille (SEL, ID, nom, statut gere, origine),
- panneau liste unique titre `Corbeille (N)` (fusion de l'entete et du contenu),
- barre d'actions placee entre la liste et les details, boutons centres:
  - groupe gauche: `Rafraichir`
  - groupe droite: `Suppr def doc(s)`, `Tout vider`
- panneau details (toggle avec `Enter`),
- footer raccourcis avec bouton `Quitter` rouge fixe en bas-droite (meme ligne),
- menu contextuel ancre a la ligne selectionnee (`m` ou clic droit), organise en sous-menus `Actions` / `Tri` / `Filtre`,
- multi-selection: `Espace` pour marquer/de-marquer la ligne courante, clic sur la colonne `SEL`, `Shift/Ctrl + clic gauche` (ou clic milieu),
- souris: hover + clic gauche pour selection, clic droit pour menu, roue pour defiler, menu contextuel cliquable,
- etat `No data` explicite quand la corbeille est vide,
- spinner d'etat pendant actions potentiellement longues (purge),
- popup de confirmation compacte avec boutons explicites (`Confirmer` / `Annuler`) et selection clavier (`Tab`, `←`, `→`, `Enter`).

Theme:
- `CORBEILLE_THEME=auto` (defaut), `dark` (Dracula) ou `light` (Alucard).
- Le rendu privilegie des fonds non opaques pour rester propre sous Ghostty.

Mode interactif:
- la TUI reste silencieuse (pas de logs/echos verbeux pendant les actions).

## Completion Zsh

- Generation:
  - `corbeille completions zsh >| ~/.dotfiles/core-system/shell/zsh/completions/_corbeille`
- Rechargement shell:
  - `exec zsh`
