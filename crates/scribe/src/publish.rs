//! Checking what mods write in the configs of those they depend on: before a mod is published, and when it is
//! installed in a project.

use crate::{Error, ResolvedMod};
use rmod::{ConfigSchema, Configs, Limits, Package};
use rmod_client::Client;

/// Checks what the mod in `package` writes in the configs of the mods it depends on by their schemas, in the
/// newest version in `registry` that will do. Returns what may not work with every value or version.
pub(crate) fn check_dependencies(
    package: &Package,
    registry: &Client,
) -> Result<Vec<String>, Error> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let own = package.config_schema().map(parse);
    // Whether it can be published was checked before.
    let own = own.and_then(Result::ok);
    for (name, dependency) in &package.manifest().dependencies {
        // One that is not there is refused by the registry.
        let Some(index) = registry.index(name).map_err(Error::Registry)? else {
            continue;
        };
        let will_do =
            |v: &&rmod_api::IndexVersion| !v.yanked && dependency.version.matches(&v.version);
        let versions = index.versions.iter().filter(will_do);
        let Some(newest) = versions.max_by(|a, b| a.version.cmp(&b.version)) else {
            let requirement = &dependency.version;
            warnings.push(format!("no version of `{name}` matches `{requirement}`"));
            continue;
        };
        let version = &newest.version;
        let archive = registry
            .download(name, version, &newest.checksum)
            .map_err(Error::Registry)?;
        let other = Package::from_archive(&archive, Limits::default()).map_err(Error::Package)?;
        let fit = match other.config_schema().map(parse) {
            None if dependency.is_config_empty() => continue,
            None => {
                errors.push(format!(
                    "{name} {version}: it takes no config, but is given one"
                ));
                continue;
            }
            Some(Ok(schema)) => schema.check_dependency(name, dependency, own.as_ref()),
            Some(Err(e)) => {
                warnings.push(format!("{name} {version}: invalid config schema: {e}"));
                continue;
            }
        };
        let of_version = |message| format!("{name} {version}: {message}");
        errors.extend(fit.errors.into_iter().map(of_version));
        warnings.extend(fit.warnings.into_iter().map(of_version));
    }
    if errors.is_empty() {
        Ok(warnings)
    } else {
        Err(Error::Passed(errors))
    }
}

/// What the mod in `package` looks like it requires of Rune without saying so, as warnings: it is only a guess.
pub(crate) fn left_out(package: &Package) -> Vec<String> {
    let manifest = package.manifest();
    if rune_manifest::rune_versions(&manifest.compat).is_err() {
        return Vec::new();
    }
    // Whether it can be read was checked before.
    let declared = rune_manifest::required_features(&manifest.runtime);
    let declared = declared.ok().flatten().unwrap_or_default();
    rune_manifest::undeclared_features(package.entry(), &declared)
        .into_iter()
        .map(|(feature, path)| {
            let more = if path.ends_with("::") { "..." } else { "" };
            format!(
                "{} names `{path}{more}`, but `requires` in [runtime.rune] of rmod.toml does not have `{}`",
                manifest.module.entry.display(),
                feature.name()
            )
        })
        .collect()
}

fn parse(schema: &str) -> Result<ConfigSchema, String> {
    let refuse = |_: &str, _: &str| {
        Err("a mod cannot name an asset, which are those of the project".to_owned())
    };
    ConfigSchema::parse(schema, rune_manifest::CONFIG_KEYWORDS, refuse)
}

/// Checks that `mods`, all those of a project, can be used together, whatever the project writes: that no two write
/// the same item of a config, nor any one that only the project decides.
pub(crate) fn check_passed(mods: &[ResolvedMod]) -> Result<(), Error> {
    let manifests = mods
        .iter()
        .map(|module| rmod::Manifest::from_mod_dir(&module.dir))
        .collect::<Result<Vec<_>, _>>()
        .map_err(Error::ModManifest)?;
    let written = manifests.iter().map(|manifest| (manifest, None));
    let configs = Configs::new(written).map_err(Error::Configs)?;
    let mut errors = Vec::new();
    for module in mods {
        let Some(path) = &module.config_schema else {
            continue;
        };
        let schema = std::fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        // One that is not valid is refused where configs are checked by it.
        if let Ok(schema) = parse(&schema) {
            errors.extend(configs.check_project_only(&module.name, &schema.project_only()));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Configs(errors))
    }
}
