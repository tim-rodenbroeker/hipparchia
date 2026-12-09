use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A bundled framework asset embedded at build time (e.g. `examples/img/hipparchia.png`).
#[derive(Debug, Clone, Copy)]
pub struct BundledAsset {
    /// Workspace-relative forward-slash path (e.g. `"examples/img/hipparchia.png"`).
    pub rel_path: &'static str,
    /// File name only (e.g. `"hipparchia.png"`).
    pub file_name: &'static str,
    /// Raw file bytes.
    pub bytes: &'static [u8],
}

/// A bundled read-only framework example embedded at build time.
#[derive(Debug, Clone, Copy)]
pub struct BundledExample {
    /// Example stem (e.g. `"ref_image"`).
    pub id: &'static str,
    /// Complete Rust sketch source.
    pub source: &'static str,
    /// Workspace-relative asset paths referenced by this example.
    pub assets: &'static [&'static str],
}

/// A starter boilerplate template parsed from `docs/content/boilerplates.md` at build time.
#[derive(Debug, Clone, Copy)]
pub struct BundledTemplate {
    /// Slug identifier (e.g. `"gif_recording"`).
    pub id: &'static str,
    /// Display title (e.g. `"GIF recording"`).
    pub title: &'static str,
    /// Short prose description from `boilerplates.md`.
    pub description: &'static str,
    /// Complete Rust sketch source.
    pub source: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/bundled_library.rs"));

/// Look up a bundled asset by its workspace-relative path.
pub fn find_bundled_asset(rel_path: &str) -> Option<&'static BundledAsset> {
    BUNDLED_ASSETS.iter().find(|a| a.rel_path == rel_path)
}

/// Look up a bundled example by its id (file stem).
pub fn find_bundled_example(id: &str) -> Option<&'static BundledExample> {
    BUNDLED_EXAMPLES.iter().find(|e| e.id == id)
}

/// Materializes all bundled example assets into `<cache_root>/bundled-assets/`
/// so read-only examples can resolve `examples/img/...` paths cleanly at runtime
/// even when the editor binary is run outside the repository checkout.
pub fn materialize_bundled_assets(cache_root: &Path) -> io::Result<PathBuf> {
    let assets_root = cache_root.join("bundled-assets");
    for asset in BUNDLED_ASSETS {
        let dest = rel_path_to_local(&assets_root, asset.rel_path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        write_bytes_if_changed(&dest, asset.bytes)?;
    }
    Ok(assets_root)
}

/// Writes a read-only example's source to `<cache_root>/examples/<id>.rs` for
/// compilation. The cached copy is owned by the editor and not user-editable.
pub fn materialize_example_source(
    cache_root: &Path,
    example: &BundledExample,
) -> io::Result<PathBuf> {
    let dir = cache_root.join("examples");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.rs", example.id));
    let normalized = example.source.replace("\r\n", "\n");
    write_bytes_if_changed(&path, normalized.as_bytes())?;
    Ok(path)
}

/// Copies a read-only example into `dest_dir` (My sketches) along with any
/// bundled image assets it references, choosing a non-colliding `.rs` filename.
pub fn duplicate_example_to_dir(
    example: &BundledExample,
    dest_dir: &Path,
    desired_stem: Option<&str>,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dest_dir)?;
    let base_stem = sanitize_stem(desired_stem.unwrap_or(example.id));
    let sketch_path = next_available_sketch_path(dest_dir, &base_stem);
    let normalized = example.source.replace("\r\n", "\n");
    fs::write(&sketch_path, normalized)?;

    for asset_rel in example.assets {
        if let Some(asset) = find_bundled_asset(asset_rel) {
            let asset_dest = rel_path_to_local(dest_dir, asset.rel_path);
            if !asset_dest.exists() {
                if let Some(parent) = asset_dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&asset_dest, asset.bytes)?;
            }
        }
    }

    Ok(sketch_path)
}

/// Creates a new editable sketch in `dest_dir` from one of the 5 starter
/// boilerplate templates. If the template references `photo.png` and no
/// `photo.png` exists in `dest_dir` yet, copies the bundled sample image there
/// so the template renders immediately.
pub fn create_sketch_from_template(
    template: &BundledTemplate,
    dest_dir: &Path,
    desired_stem: Option<&str>,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dest_dir)?;
    let base_stem = sanitize_stem(desired_stem.unwrap_or(template.id));
    let sketch_path = next_available_sketch_path(dest_dir, &base_stem);
    fs::write(&sketch_path, template.source)?;

    if template.source.contains("\"photo.png\"") {
        let photo_dest = dest_dir.join("photo.png");
        if !photo_dest.exists() {
            if let Some(sample) = BUNDLED_ASSETS.first() {
                fs::write(&photo_dest, sample.bytes)?;
            }
        }
    }

    Ok(sketch_path)
}

/// Lists `.rs` sketch files directly inside `dir`, sorted alphabetically
/// (case-insensitive).
pub fn list_user_sketches(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("rs"))
        .collect();
    files.sort_by(|a, b| {
        let ka = a
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let kb = b
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        ka.cmp(&kb)
    });
    files
}

fn rel_path_to_local(base: &Path, rel_slash_path: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for segment in rel_slash_path.split('/') {
        if !segment.is_empty() {
            out.push(segment);
        }
    }
    out
}

fn sanitize_stem(raw: &str) -> String {
    let trimmed = raw.trim().strip_suffix(".rs").unwrap_or(raw.trim());
    let mut out = String::new();
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if ch.is_whitespace() && !out.ends_with('_') {
            out.push('_');
        }
    }
    if out.is_empty() {
        "sketch".to_string()
    } else {
        out
    }
}

fn next_available_sketch_path(dir: &Path, stem: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.rs"));
    if !first.exists() {
        return first;
    }
    let mut idx = 2u32;
    loop {
        let candidate = dir.join(format!("{stem}_{idx}.rs"));
        if !candidate.exists() {
            return candidate;
        }
        idx += 1;
    }
}

fn write_bytes_if_changed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Ok(existing) = fs::read(path) {
        if existing == bytes {
            return Ok(());
        }
    }
    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_all_examples_assets_and_5_templates() {
        let workspace_examples_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root")
            .join("examples");
        let disk_count = fs::read_dir(&workspace_examples_dir)
            .expect("read examples/")
            .flatten()
            .filter(|e| {
                let p = e.path();
                p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("rs")
            })
            .count();

        assert!(disk_count >= 64, "expected framework examples on disk");
        assert_eq!(
            BUNDLED_EXAMPLES.len(),
            disk_count,
            "every framework example in examples/*.rs must be bundled"
        );
        assert_eq!(
            BUNDLED_TEMPLATES.len(),
            5,
            "expected all 5 boilerplates from docs/content/boilerplates.md"
        );
        assert!(
            find_bundled_asset("examples/img/hipparchia.png").is_some(),
            "expected examples/img/hipparchia.png asset to be bundled"
        );

        let ref_image = find_bundled_example("ref_image").expect("ref_image example exists");
        assert!(
            ref_image.assets.contains(&"examples/img/hipparchia.png"),
            "ref_image must declare its image asset dependency"
        );

        let titles: Vec<&str> = BUNDLED_TEMPLATES.iter().map(|t| t.title).collect();
        assert_eq!(
            titles,
            vec![
                "Minimal",
                "GIF recording",
                "With state",
                "Mouse interaction",
                "Image"
            ]
        );
        for tpl in BUNDLED_TEMPLATES {
            assert!(tpl.source.contains("use hipparchia::prelude::*;"));
            assert!(tpl.source.contains("hipparchia::run("));
        }
    }

    #[test]
    fn duplicate_example_copies_source_and_assets_and_avoids_overwriting() {
        let temp = tempfile::tempdir().expect("tempdir");
        let ref_image = find_bundled_example("ref_image").expect("ref_image");

        let first = duplicate_example_to_dir(ref_image, temp.path(), None).expect("duplicate 1");
        assert_eq!(first, temp.path().join("ref_image.rs"));
        assert!(first.is_file());
        assert!(temp.path().join("examples/img/hipparchia.png").is_file());

        let second = duplicate_example_to_dir(ref_image, temp.path(), None).expect("duplicate 2");
        assert_eq!(second, temp.path().join("ref_image_2.rs"));
        assert!(second.is_file());
    }

    #[test]
    fn create_from_image_template_creates_sketch_and_sample_photo() {
        let temp = tempfile::tempdir().expect("tempdir");
        let image_tpl = BUNDLED_TEMPLATES
            .iter()
            .find(|t| t.id == "image")
            .expect("image template");

        let path = create_sketch_from_template(image_tpl, temp.path(), Some("my_photo_sketch"))
            .expect("create from template");
        assert_eq!(path, temp.path().join("my_photo_sketch.rs"));
        assert!(path.is_file());
        assert!(temp.path().join("photo.png").is_file());
    }

    #[test]
    fn materialize_bundled_assets_writes_expected_paths() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = materialize_bundled_assets(temp.path()).expect("materialize assets");
        assert!(root.join("examples/img/hipparchia.png").is_file());
    }
}
