use cadmustera::assets::asset_file_name;
use cadmustera::{DocumentEngine, DocumentEvent, ExtractionOptions};
use clap::{Parser, Subcommand, ValueEnum};
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "cadmustera",
    version,
    about = "Extract PDF, Office, HTML, and OpenDocument files locally"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Extract a document
    Extract {
        /// Input document (PDF, Office, HTML, ODT, ODS, ODP)
        input: PathBuf,
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
        /// Output file (defaults to stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Write images here as `<sha256>.<ext>`; otherwise they are not saved
        #[arg(long)]
        assets_dir: Option<PathBuf>,
        /// Maximum pages/slides/worksheets
        #[arg(long)]
        max_pages: Option<u32>,
        /// CPU cores to use at most; 0 means all
        #[arg(long, default_value_t = 1)]
        threads: usize,
    },
    /// Write document.md, document.json and images/ into a directory
    Export {
        input: PathBuf,
        out_dir: PathBuf,
        /// CPU cores to use at most; 0 means all
        #[arg(long, default_value_t = 1)]
        threads: usize,
    },
    /// List parsers and the formats they handle
    Capabilities,
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputFormat {
    /// The whole document AST as JSON
    Json,
    Markdown,
    /// One JSON event per line, written as parsing progresses
    Events,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let engine = DocumentEngine::new();
    match Cli::parse().command {
        Commands::Capabilities => {
            println!(
                "{}",
                serde_json::to_string_pretty(&engine.registered_capabilities())?
            );
        }
        Commands::Export {
            input,
            out_dir,
            threads,
        } => {
            let opts = ExtractionOptions {
                threads,
                ..ExtractionOptions::default()
            };
            let doc = engine.extract_to_dir(&input, &out_dir, &opts)?;
            for w in &doc.warnings {
                eprintln!("page {}: {}: {}", w.page.unwrap_or(0), w.code, w.message);
            }
        }
        Commands::Extract {
            input,
            format,
            output,
            assets_dir,
            max_pages,
            threads,
        } => {
            let mut opts = ExtractionOptions {
                filename: input.file_name().and_then(|s| s.to_str()).map(Into::into),
                temp_dir: assets_dir.clone(),
                threads,
                ..ExtractionOptions::default()
            };
            if let Some(mp) = max_pages {
                opts.limits.max_pages = mp;
            }
            let mut out: Box<dyn Write> = match &output {
                Some(path) => Box::new(std::io::BufWriter::new(std::fs::File::create(path)?)),
                None => Box::new(std::io::stdout().lock()),
            };

            match format {
                OutputFormat::Events => {
                    let bytes = std::fs::read(&input)?;
                    engine.extract(bytes, &opts, &mut |event: DocumentEvent| {
                        if let (DocumentEvent::Asset(asset), Some(dir)) = (&event, &assets_dir) {
                            std::fs::create_dir_all(dir)?;
                            std::fs::write(
                                dir.join(asset_file_name(&asset.metadata)),
                                &asset.bytes,
                            )?;
                        }
                        let line = serde_json::to_string(&event).map_err(std::io::Error::other)?;
                        writeln!(out, "{line}")?;
                        Ok(())
                    })?;
                }
                OutputFormat::Json => {
                    let ex = engine.extract_file(&input, &opts)?;
                    serde_json::to_writer_pretty(&mut out, &ex.document)?;
                    writeln!(out)?;
                }
                OutputFormat::Markdown => {
                    let ex = engine.extract_file(&input, &opts)?;
                    write!(out, "{}", ex.document.to_markdown())?;
                }
            }
            out.flush()?;
        }
    }
    Ok(())
}
