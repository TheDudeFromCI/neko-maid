//! The NekoMaid UI asset and its loader.

use std::sync::Arc;
use std::time::Instant;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext, LoadDirectError};
use bevy::prelude::*;

use crate::compile::{ArgValues, Args, Program, compile_variants, declared_args};
use crate::lang::ast::{Item, Module};
use crate::lang::{NekoError, parse};
use crate::value::Value;

/// The import prefix of the widgets that come with NekoMaid, such as
/// `import "neko://progress-bar";`.
pub const BUILTIN_PREFIX: &str = "neko://";

/// The names of the widget files that come with NekoMaid.
pub const BUILTIN_WIDGETS: &[&str] = &[
    "progress-bar",
    "loading-spinner",
    "tooltip",
    "number-spinner",
    "selector",
    "dropdown",
    "tree-view",
    "scroll-pane",
];

/// A compiled NekoMaid UI file.
///
/// A file with compile-time args (`arg theme of [...];`) is compiled once for
/// every combination of their values, so switching args only picks another
/// compiled program.
#[derive(Debug, Asset, TypePath, Clone)]
pub struct NekoMaidUI {
    /// The parsed module, with imports merged in.
    module: Arc<Module>,
    /// The compile-time args and their allowed values, defaults first.
    args: ArgValues,
    /// The compiled program of every combination of args. The first one has
    /// every arg at its default.
    variants: Vec<(Args, Arc<Program>)>,
}

impl NekoMaidUI {
    /// Parses and compiles NekoMaid source code that has no imports.
    ///
    /// This is useful for tests and for UIs that are generated at runtime.
    /// Files loaded through the asset server support `import` statements.
    pub fn from_source(src: &str) -> Result<Self, NekoError> {
        Self::from_module(parse(src)?)
    }

    /// Compiles every combination of a module's compile-time args.
    fn from_module(module: Module) -> Result<Self, NekoError> {
        let args = declared_args(&module)?;
        let variants = compile_variants(&module)?;
        Ok(Self {
            module: Arc::new(module),
            args,
            variants,
        })
    }

    /// Returns the program compiled with every compile-time arg at its
    /// default.
    pub fn program(&self) -> &Arc<Program> {
        &self.variants[0].1
    }

    /// Returns the compile-time args and their allowed values. The first
    /// value of each is its default.
    pub fn args(&self) -> &[(Arc<str>, Vec<Value>)] {
        &self.args
    }

    /// Returns the program compiled for the given args. Args that are not
    /// given use their default. Returns an error naming the first arg that
    /// is unknown or has a value that is not allowed.
    pub fn program_for<'a>(
        &self,
        args: impl IntoIterator<Item = (&'a str, &'a Value)> + Clone,
    ) -> Result<&Arc<Program>, String> {
        for (name, value) in args.clone() {
            match self.args.iter().find(|(n, _)| &**n == name) {
                None => return Err(format!("the UI does not declare an arg named `@{name}`")),
                Some((_, values)) if !values.contains(value) => {
                    let allowed = values
                        .iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(format!(
                        "`{value}` is not a value of `@{name}`; expected one of {allowed}"
                    ));
                }
                Some(_) => {}
            }
        }
        let wanted = |name: &str| args.clone().into_iter().find(|(n, _)| *n == name);
        let (_, program) = self
            .variants
            .iter()
            .find(|(combo, _)| {
                combo
                    .iter()
                    .zip(&self.args)
                    .all(|((name, v), (_, values))| match wanted(name) {
                        Some((_, w)) => v == w,
                        None => *v == values[0],
                    })
            })
            .expect("every combination is compiled");
        Ok(program)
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
        // top level layouts, in place of the import statement. Conditional
        // imports are always loaded; their items are kept in a block that is
        // only compiled when the condition holds.
        let mut merged = Module::default();
        for item in module.items {
            let Item::Import(import, condition, span) = item else {
                merged.items.push(item);
                continue;
            };
            let mut file = if import.ends_with(".neko_ui") {
                import.clone()
            } else {
                format!("{import}.neko_ui")
            };
            // The widgets that come with NekoMaid.
            if let Some(name) = file.strip_prefix(BUILTIN_PREFIX) {
                file = format!("embedded://neko_maid/widgets/{name}");
            }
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
            let items = loaded
                .get()
                .module
                .items
                .iter()
                .filter(|item| !matches!(item, Item::Layout(_)))
                .cloned();
            match condition {
                None => merged.items.extend(items),
                Some(c) => merged.items.push(Item::Block(Some(c), items.collect())),
            }
        }

        let asset =
            Self::Asset::from_module(merged).map_err(|error| NekoMaidAssetLoaderError::Syntax {
                path: path.clone(),
                error,
            })?;

        debug!(
            "Loaded NekoMaid UI {path} in {} ms.",
            now.elapsed().as_millis()
        );

        Ok(asset)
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
