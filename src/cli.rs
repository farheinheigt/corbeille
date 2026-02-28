use std::path::PathBuf;

use clap::{Parser, Subcommand};
use clap_complete::Shell;

#[derive(Parser, Debug)]
#[command(
    name = "corbeille",
    version,
    about = "Gestionnaire de corbeille macOS (sans commande: TUI, sinon delete/list/purge)"
)]
pub struct Cli {
    /// Ouvrir automatiquement les Reglages macOS (Full Disk Access) en cas d'acces refuse a ~/.Trash
    #[arg(long, global = true)]
    pub open_settings: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Supprimer vers la corbeille via /usr/bin/trash (sans sudo)
    Delete {
        /// Fichier(s)/dossier(s) a envoyer vers la corbeille
        paths: Vec<PathBuf>,
    },
    /// Lister le contenu de la corbeille
    List {
        /// Sortie JSON
        #[arg(long)]
        json: bool,
    },
    /// Vider completement la corbeille (destructif)
    Purge {
        /// Confirmation explicite
        #[arg(long)]
        yes: bool,
    },
    /// Generer la completion shell
    Completions {
        /// Shell cible
        shell: Shell,
    },
}
