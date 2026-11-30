//! The NekoMaid UI asset and its loader.

use std::sync::Arc;
use std::time::Instant;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext, LoadDirectError};
use bevy::prelude::*;

use crate::compile::{Program, compile};
use crate::lang::ast::{Item, Module};
use crate::lang::{NekoError, parse};

/// A compiled NekoMaid UI file.
#[derive(Debug, Asset, TypePath, Clone)]
pub struct NekoMaidUI {
    /// The parsed module, with imports merged in.
    module: Arc<Module>,
    /// The compiled program.
    program: Arc<Program>,
}

impl NekoMaidUI {
    /// Parses and compiles NekoMaid source code that has no imports.
    ///
    /// This is useful for tests and for UIs that are generated at runtime.
    /// Files loaded through the asset server support `import` statements.
    pub fn from_source(src: &str) -> Result<Self, NekoError> {
        let module = parse(src)?;
        let program = compile(&module)?;
        Ok(Self {
            module: Arc::new(module),
            program: Arc::new(program),
        })
    }

    /// Returns the compiled program.
    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }
}

/// The asset loader for `.neko_ui` files.
#[derive(Debug, Default)]
pub struct NekoMaidAssetLoader;

impl AssetLoader for NekoMaidAssetLoader {
    type Asset = NekoMaidUI;
    type Settings = ();
    type Error = NekoMaidAssetLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let now = Instant::now();
        let path = load_context.path().display().to_string();

        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let text = String::from_utf8(bytes)?;

        let module = parse(&text).map_err(|error| NekoMaidAssetLoaderError::Syntax {
            path: path.clone(),
            error,
        })?;

        // Resolve imports. Imported files contribute everything except their
        // top level layouts, in place of the import statement.
        let mut merged = Module::default();
        for item in module.items {
            let Item::Import(import, span) = item else {
                merged.items.push(item);
                continue;
            };
            let file = if import.ends_with(".neko_ui") {
                import.clone()
            } else {
                format!("{import}.neko_ui")
            };
            let asset_path = load_context
                .asset_path()
                .resolve_embed(&file)
                .map_err(|e| NekoMaidAssetLoaderError::Syntax {
                    path: path.clone(),
                    error: NekoError::new(span, format!("invalid import path `{import}`: {e}")),
                })?;
            let loaded = load_context
                .loader()
                .immediate()
                .load::<NekoMaidUI>(asset_path)
                .await?;
            for item in loaded.get().module.items.iter() {
                if !matches!(item, Item::Layout(_)) {
                    merged.items.push(item.clone());
                }
            }
        }

        let program = compile(&merged).map_err(|error| NekoMaidAssetLoaderError::Syntax {
            path: path.clone(),
            error,
        })?;

        debug!(
            "Loaded NekoMaid UI {path} in {} ms.",
            now.elapsed().as_millis()
        );

        Ok(NekoMaidUI {
            module: Arc::new(merged),
            program: Arc::new(program),
        })
    }

    fn extensions(&self) -> &[&str] {
        &["neko_ui"]
    }
}

/// Errors that can occur while loading a NekoMaid UI file.
#[derive(Debug, thiserror::Error)]
pub enum NekoMaidAssetLoaderError {
    /// An I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// The file is not valid UTF-8.
    #[error("invalid UTF-8: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),

    /// The file contains a syntax or compile error.
    #[error("{path}:{error}")]
    Syntax {
        /// The file.
        path: String,
        /// The error.
        error: NekoError,
    },

    /// An imported file failed to load.
    #[error("{0}")]
    Import(#[from] LoadDirectError),
}
