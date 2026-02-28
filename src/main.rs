mod cli;
mod model;
mod store;
mod trash;
mod tui;

use std::io;

use anyhow::{Result, bail};
use clap::CommandFactory;
use clap::Parser;
use clap_complete::generate;

use cli::{Cli, Commands};

fn print_items(items: &[model::TrashItem]) {
    println!("{:>4}  {:<36}  {:<6}  {}", "ID", "NOM", "GERE", "ORIGINE");
    for item in items {
        let origin = item
            .original_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string());
        println!(
            "{:>4}  {:<36}  {:<6}  {}",
            item.id,
            item.name,
            if item.managed { "oui" } else { "non" },
            origin
        );
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let store_path = store::default_store_path()?;
    let mut store = store::Store::load(&store_path)?;

    match cli.command {
        None => {
            trash::ensure_trash_access(cli.open_settings)?;
            tui::run_tui()?;
        }
        Some(command) => match command {
            Commands::Delete { paths } => {
                if paths.is_empty() {
                    bail!("Aucun chemin fourni. Exemple: corbeille delete fichier.txt");
                }
                trash::ensure_trash_access(cli.open_settings)?;
                let report = trash::delete_paths(&paths, &mut store)?;
                store.save(&store_path)?;
                println!(
                    "Suppression terminee: {} element(s), metadata enregistree pour {} element(s).",
                    report.deleted_count, report.managed_count
                );
                for warning in report.warnings {
                    eprintln!("[warn] {warning}");
                }
            }
            Commands::List { json } => {
                trash::ensure_trash_access(cli.open_settings)?;
                let items = trash::list_items(&store)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("Corbeille vide.");
                } else {
                    print_items(&items);
                }
            }
            Commands::Purge { yes } => {
                if !yes {
                    bail!("Action destructive. Relance avec --yes pour confirmer.");
                }

                trash::ensure_trash_access(cli.open_settings)?;
                trash::empty_trash(&mut store)?;
                store.save(&store_path)?;
                println!("Corbeille videe.");
            }
            Commands::Completions { shell } => {
                let mut cmd = Cli::command();
                generate(shell, &mut cmd, "corbeille", &mut io::stdout());
            }
        },
    }

    Ok(())
}
