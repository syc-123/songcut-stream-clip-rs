//! Font discovery (studio/common.py system_fonts / font_face / font / FONT_LABELS).
//!
//! Family and style names follow FreeType's rules (what Pillow's `getname()` reports), so a
//! project that names "Microsoft YaHei" finds the same file as in the Python studio.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use rustybuzz::ttf_parser::{self, Tag};
use serde_json::Value;

/// Chinese names for common Windows fonts (the font files report English family names).
pub const FONT_LABELS: [(&str, &str); 29] = [
    ("Microsoft YaHei", "微软雅黑"),
    ("Microsoft YaHei UI", "微软雅黑 UI"),
    ("SimHei", "黑体"),
    ("SimSun", "宋体"),
    ("NSimSun", "新宋体"),
    ("KaiTi", "楷体"),
    ("FangSong", "仿宋"),
    ("DengXian", "等线"),
    ("YouYuan", "幼圆"),
    ("LiSu", "隶书"),
    ("STXihei", "华文细黑"),
    ("STKaiti", "华文楷体"),
    ("STSong", "华文宋体"),
    ("STFangsong", "华文仿宋"),
    ("STZhongsong", "华文中宋"),
    ("STXingkai", "华文行楷"),
    ("STLiti", "华文隶书"),
    ("STHupo", "华文琥珀"),
    ("STCaiyun", "华文彩云"),
    ("STXinwei", "华文新魏"),
    ("FZShuTi", "方正舒体"),
    ("FZYaoTi", "方正姚体"),
    ("Microsoft JhengHei", "微軟正黑體"),
    ("MingLiU", "細明體"),
    ("PMingLiU", "新細明體"),
    ("Source Han Sans SC", "思源黑体"),
    ("Source Han Serif SC", "思源宋体"),
    ("Noto Sans CJK SC", "思源黑体 (Noto)"),
    ("Noto Serif CJK SC", "思源宋体 (Noto)"),
];

pub fn font_label(family: &str) -> Option<&'static str> {
    FONT_LABELS.iter().find(|(name, _)| *name == family).map(|(_, label)| *label)
}

/// The theme fonts (common.py FONT_FILES): Windows file first, then the Linux fallback.
const FONT_FILES: [(&str, [&str; 2]); 5] = [
    ("sans", ["msyh.ttc", "NotoSansCJK-Regular.ttc"]),
    ("sans_bold", ["msyhbd.ttc", "NotoSansCJK-Bold.ttc"]),
    ("serif", ["NotoSerifSC-VF.ttf", "NotoSerifCJK-Bold.ttc"]),
    ("english", ["georgiab.ttf", "DejaVuSerif-Bold.ttf"]),
    ("time", ["consolab.ttf", "DejaVuSansMono-Bold.ttf"]),
];

const BOLD_STYLES: [&str; 6] = ["bold", "粗体", "semibold", "demibold", "heavy", "black"];
const REGULAR_STYLES: [&str; 4] = ["regular", "normal", "book", "roman"];

/// One face of a font file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FaceRef {
    pub path: PathBuf,
    pub index: u32,
}

/// An installed (or bundled) family.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub label: String,
    pub regular: Option<FaceRef>,
    pub bold: Option<FaceRef>,
    pub bundled: bool,
}

/// fonts.json entry of a bundled open-source font (web/fonts).
#[derive(Clone, Debug, PartialEq)]
pub struct BundledFont {
    pub family: String,
    pub label: String,
    pub file: String,
    /// "400", or a variable range such as "100 900".
    pub weight: String,
    pub category: String,
}

/// All families, in discovery order (bundled first, then folder scan order).
#[derive(Clone, Debug, Default)]
pub struct FontRegistry {
    pub bundled_dir: PathBuf,
    pub bundled: Vec<BundledFont>,
    pub families: Vec<(String, Family)>,
    index: HashMap<String, usize>,
}

/// Where the studio looks for fonts: the bundled folder first, then the system folders.
pub fn scan_dirs(bundled_dir: &Path) -> Vec<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let mut dirs = vec![bundled_dir.to_path_buf()];
    dirs.extend(env("SONGCUT_FONT_DIR"));
    dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
    dirs.extend(env("LOCALAPPDATA").map(|local| local.join("Microsoft").join("Windows").join("Fonts")));
    dirs.push(PathBuf::from("/usr/share/fonts"));
    dirs
}

/// The folders searched for the theme fonts (common.py FONT_DIRS).
fn theme_font_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("SONGCUT_FONT_DIR").filter(|value| !value.is_empty()).map(PathBuf::from).into_iter().collect();
    dirs.extend(
        [r"C:\Windows\Fonts", "/usr/share/fonts/opentype/noto", "/usr/share/fonts/truetype/dejavu"].map(PathBuf::from),
    );
    dirs
}

pub fn read_bundled(bundled_dir: &Path) -> Vec<BundledFont> {
    let Ok(text) = std::fs::read_to_string(bundled_dir.join("fonts.json")) else { return Vec::new() };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let field = |item: &Value, key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    items
        .iter()
        .map(|item| BundledFont {
            family: field(item, "family"),
            label: field(item, "label"),
            file: field(item, "file"),
            weight: field(item, "weight"),
            category: field(item, "category"),
        })
        .collect()
}

impl FontRegistry {
    /// Scan the bundled fonts and `dirs` (common.py system_fonts).
    pub fn scan(bundled_dir: &Path, dirs: &[PathBuf]) -> FontRegistry {
        let mut registry = FontRegistry {
            bundled_dir: bundled_dir.to_path_buf(),
            bundled: read_bundled(bundled_dir),
            ..Default::default()
        };
        // Variable fonts (-VF) are left out here because the export would draw their default
        // (thinnest) instance; the cover editor uses them in the browser.
        for item in registry.bundled.clone() {
            let path = bundled_dir.join(&item.file);
            if !path.is_file() || item.weight.contains(' ') {
                continue;
            }
            let face = FaceRef { path, index: 0 };
            let bold = item.weight.trim().parse::<i64>().is_ok_and(|weight| weight >= 600);
            registry.insert(
                item.family.clone(),
                Family {
                    label: item.label.clone(),
                    regular: (!bold).then(|| face.clone()),
                    bold: bold.then_some(face),
                    bundled: true,
                },
            );
        }
        for folder in dirs {
            if !folder.is_dir() || same_dir(folder, bundled_dir) {
                continue;
            }
            for path in font_files(folder) {
                registry.add_file(&path);
            }
        }
        registry.families.retain(|(_, family)| family.regular.is_some() || family.bold.is_some());
        registry.index = registry.families.iter().enumerate().map(|(index, (name, _))| (name.clone(), index)).collect();
        registry
    }

    fn insert(&mut self, name: String, family: Family) {
        match self.index.get(&name) {
            Some(&index) => self.families[index].1 = family,
            None => {
                self.index.insert(name.clone(), self.families.len());
                self.families.push((name, family));
            }
        }
    }

    fn add_file(&mut self, path: &Path) {
        let Ok(data) = std::fs::read(path) else { return };
        let collection = ttf_parser::fonts_in_collection(&data);
        let count = collection.unwrap_or(1).min(16);
        for index in 0..count {
            let Some((family, style)) = face_names(&data, index) else { break };
            let Some(family) = family.filter(|family| !family.is_empty()) else { continue };
            let entry_index = match self.index.get(&family) {
                Some(&index) => index,
                None => {
                    let label = font_label(&family).unwrap_or(&family).to_string();
                    self.insert(family.clone(), Family { label, regular: None, bold: None, bundled: false });
                    self.index[&family]
                }
            };
            let entry = &mut self.families[entry_index].1;
            if entry.bundled {
                continue;
            }
            let lower = style.unwrap_or_default().to_lowercase();
            let face = FaceRef { path: path.to_path_buf(), index };
            let boldish = BOLD_STYLES.iter().any(|word| lower.contains(word));
            let regular_name = REGULAR_STYLES.contains(&lower.as_str());
            if lower == "bold" || (boldish && entry.bold.is_none()) {
                entry.bold = Some(face);
            } else if (regular_name || (!boldish && entry.regular.is_none()))
                && (entry.regular.is_none() || regular_name)
            {
                entry.regular = Some(face);
            }
            let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(extension.as_str(), "ttc" | "otc") {
                break;
            }
        }
    }

    pub fn get(&self, family: &str) -> Option<&Family> {
        self.index.get(family).map(|&index| &self.families[index].1)
    }

    /// (path, index) of an installed family, preferring the bold face when asked.
    pub fn font_face(&self, family: &str, bold: bool) -> Option<&FaceRef> {
        let entry = self.get(family)?;
        (if bold { entry.bold.as_ref() } else { None }).or(entry.regular.as_ref()).or(entry.bold.as_ref())
    }

    /// The editor's font list: bundled (fonts.json order), Chinese-named common fonts, then A-Z.
    pub fn font_list(&self) -> Vec<(&str, &Family)> {
        let order: HashMap<&str, usize> =
            self.bundled.iter().enumerate().map(|(index, item)| (item.family.as_str(), index)).collect();
        let mut fonts: Vec<(&str, &Family)> =
            self.families.iter().map(|(name, family)| (name.as_str(), family)).collect();
        // Python keeps the last index for duplicate families in fonts.json.
        let key = |name: &str, family: &Family| {
            (
                !family.bundled,
                order.get(name).copied().unwrap_or(0),
                font_label(name).is_none(),
                family.label.to_lowercase(),
            )
        };
        fonts.sort_by_key(|a| key(a.0, a.1));
        fonts
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Font files under `folder`, in Python `sorted(folder.rglob("*"))` order.
fn font_files(folder: &Path) -> Vec<PathBuf> {
    fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&path, found),
                Ok(_) => {
                    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
                    if matches!(extension.as_str(), "ttf" | "ttc" | "otf" | "otc") && path.is_file() {
                        found.push(path);
                    }
                }
                Err(_) => {}
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, &mut found);
    found.sort_by(|a, b| path_order(a, b));
    found
}

/// pathlib ordering: component by component, case-insensitive on Windows.
fn path_order(a: &Path, b: &Path) -> Ordering {
    let parts = |path: &Path| -> Vec<String> {
        path.components()
            .map(|part| {
                let text = part.as_os_str().to_string_lossy().into_owned();
                if cfg!(windows) {
                    text.to_lowercase()
                } else {
                    text
                }
            })
            .collect()
    };
    parts(a).cmp(&parts(b))
}

/// FreeType's (family, style) names of face `index`, or `None` when the face cannot be read.
pub fn face_names(data: &[u8], index: u32) -> Option<(Option<String>, Option<String>)> {
    let face = ttf_parser::Face::parse(data, index).ok()?;
    // Pillow opens fonts at 12 px; bitmap-only fonts (colour emoji) fail there and are skipped.
    let tables = face.tables();
    if tables.glyf.is_none() && tables.cff.is_none() && tables.cff2.is_none() {
        return None;
    }
    let os2 = face.raw_face().table(Tag::from_bytes(b"OS/2"));
    let fs_selection = os2.filter(|table| table.len() >= 64).map(|table| u16::from_be_bytes([table[62], table[63]]));
    let version = os2.filter(|table| table.len() >= 2).map(|table| u16::from_be_bytes([table[0], table[1]]));
    // sfobjs.c: "use the WWS names if available" — WWS bit set means the typographic names
    // already follow the weight/width/slope model.
    let wws = version.is_some() && fs_selection.is_some_and(|bits| bits & 256 != 0);
    let name = |id: u16| freetype_name(&face, id);
    let (family, style) = if wws {
        (name(16).or_else(|| name(1)), name(17).or_else(|| name(2)))
    } else {
        (name(21).or_else(|| name(16)).or_else(|| name(1)), name(22).or_else(|| name(17)).or_else(|| name(2)))
    };
    Some((family, style))
}

/// FreeType tt_face_get_name: prefer an English Windows record, then Apple, then Unicode;
/// characters outside printable ASCII become '?'.
fn freetype_name(face: &ttf_parser::Face, name_id: u16) -> Option<String> {
    let mut found_win: Option<ttf_parser::name::Name> = None;
    let mut is_english = false;
    let mut found_apple_roman = None;
    let mut found_apple_english = None;
    let mut found_unicode = None;
    for record in face.names() {
        if record.name_id != name_id || record.name.is_empty() {
            continue;
        }
        match record.platform_id {
            ttf_parser::PlatformId::Unicode | ttf_parser::PlatformId::Iso => found_unicode = Some(record),
            ttf_parser::PlatformId::Macintosh => {
                if record.language_id == 0 {
                    found_apple_english = Some(record);
                } else if record.encoding_id == 0 {
                    found_apple_roman = Some(record);
                }
            }
            ttf_parser::PlatformId::Windows
                if (found_win.is_none() || record.language_id & 0x3ff == 9)
                    && matches!(record.encoding_id, 0 | 1 | 10) =>
            {
                is_english = record.language_id & 0x3ff == 9;
                found_win = Some(record);
            }
            _ => {}
        }
    }
    let found_apple = found_apple_english.or(found_apple_roman);
    let (record, utf16) = match (found_win, found_apple, found_unicode) {
        (Some(win), apple, _) if !(apple.is_some() && !is_english) => (win, true),
        (_, Some(apple), _) => (apple, false),
        (_, _, Some(unicode)) => (unicode, true),
        _ => return None,
    };
    let codes: Vec<u16> = if utf16 {
        record.name.as_chunks::<2>().0.iter().map(|pair| u16::from_be_bytes(*pair)).collect()
    } else {
        record.name.iter().map(|&byte| u16::from(byte)).collect()
    };
    let text: String = codes
        .into_iter()
        .take_while(|&code| code != 0)
        .map(|code| if (32..=127).contains(&code) { char::from(code as u8) } else { '?' })
        .collect();
    Some(text)
}

/// A theme font file (common.py `font(name, size)`): `None` when none is installed, in which
/// case the Python studio fell back to Pillow's built-in font.
pub fn theme_font_path(name: &str) -> Option<PathBuf> {
    if let Some(remote) = REMOTE.get() {
        return remote.theme.get(name).cloned();
    }
    let files = FONT_FILES.iter().find(|(key, _)| *key == name)?.1;
    theme_font_dirs().into_iter().flat_map(|dir| files.map(|file| dir.join(file))).find(|path| path.is_file())
}

/// Font file contents, loaded once per path. With a remote registry (the browser preview) the
/// bytes come from [`provide`]; a path not provided yet is noted for [`take_missing`].
pub fn font_data(path: &Path) -> Option<Arc<Vec<u8>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>> = OnceLock::new();
    if let Some(remote) = REMOTE.get() {
        let files = remote.files.lock().ok()?;
        if let Some(data) = files.get(path) {
            return Some(data.clone());
        }
        drop(files);
        let mut missing = remote.missing.lock().ok()?;
        if !missing.iter().any(|known| known == path) {
            missing.push(path.to_path_buf());
        }
        return None;
    }
    let cache = CACHE.get_or_init(Default::default);
    if let Some(data) = cache.lock().ok()?.get(path) {
        return Some(data.clone());
    }
    let data = Arc::new(std::fs::read(path).ok()?);
    cache.lock().ok()?.insert(path.to_path_buf(), data.clone());
    Some(data)
}

/// A registry described by the studio (the browser preview has no font folders): font files
/// arrive on demand.
struct Remote {
    theme: HashMap<String, PathBuf>,
    files: Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>,
    missing: Mutex<Vec<PathBuf>>,
}

static REMOTE: OnceLock<Remote> = OnceLock::new();

/// The registry and theme fonts as JSON (`/api/font-registry`), for [`init_remote`].
pub fn registry_json() -> Value {
    let registry = registry();
    let face = |face: &Option<FaceRef>| {
        face.as_ref().map_or(Value::Null, |face| serde_json::json!({"path": face.path, "index": face.index}))
    };
    let families: Vec<Value> = registry
        .families
        .iter()
        .map(|(name, family)| {
            serde_json::json!({
                "name": name, "label": family.label, "bundled": family.bundled,
                "regular": face(&family.regular), "bold": face(&family.bold),
            })
        })
        .collect();
    let bundled: Vec<Value> = registry
        .bundled
        .iter()
        .map(|item| {
            serde_json::json!({"family": item.family, "label": item.label, "file": item.file,
                "weight": item.weight, "category": item.category})
        })
        .collect();
    let theme: serde_json::Map<String, Value> = FONT_FILES
        .iter()
        .filter_map(|(name, _)| theme_font_path(name).map(|path| (name.to_string(), serde_json::json!(path))))
        .collect();
    serde_json::json!({"bundledDir": registry.bundled_dir, "bundled": bundled, "families": families, "theme": theme})
}

/// Whether `path` is a font file the registry knows (what `/api/font-file` may serve).
pub fn is_known_font(path: &Path) -> bool {
    let registry = registry();
    registry.families.iter().any(|(_, family)| {
        [&family.regular, &family.bold].iter().any(|face| face.as_ref().is_some_and(|face| face.path == path))
    }) || FONT_FILES.iter().any(|(name, _)| theme_font_path(name).as_deref() == Some(path))
}

/// Use the studio's registry (from [`registry_json`]) instead of scanning folders. Once only.
pub fn init_remote(description: &Value) -> bool {
    let path = |value: &Value| value.as_str().map(PathBuf::from);
    let face =
        |value: &Value| Some(FaceRef { path: path(value.get("path")?)?, index: value.get("index")?.as_u64()? as u32 });
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut registry = FontRegistry {
        bundled_dir: description.get("bundledDir").and_then(path).unwrap_or_default(),
        ..Default::default()
    };
    for item in description.get("bundled").and_then(Value::as_array).into_iter().flatten() {
        registry.bundled.push(BundledFont {
            family: text(item, "family"),
            label: text(item, "label"),
            file: text(item, "file"),
            weight: text(item, "weight"),
            category: text(item, "category"),
        });
    }
    for item in description.get("families").and_then(Value::as_array).into_iter().flatten() {
        let family = Family {
            label: text(item, "label"),
            regular: item.get("regular").and_then(face),
            bold: item.get("bold").and_then(face),
            bundled: item.get("bundled").and_then(Value::as_bool).unwrap_or(false),
        };
        registry.insert(text(item, "name"), family);
    }
    let theme = description
        .get("theme")
        .and_then(Value::as_object)
        .map(|map| map.iter().filter_map(|(key, value)| Some((key.clone(), path(value)?))).collect())
        .unwrap_or_default();
    let remote = Remote { theme, files: Mutex::new(HashMap::new()), missing: Mutex::new(Vec::new()) };
    REMOTE.set(remote).is_ok() && REGISTRY.set(registry).is_ok()
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Changes whenever a font file arrives (remote registry): pictures painted before may have
/// used a fallback font, so caches of painted text include it in their keys.
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Hand over a font file's bytes (remote registry).
pub fn provide(path: &Path, data: Vec<u8>) {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(remote) = REMOTE.get() {
        if let Ok(mut files) = remote.files.lock() {
            files.insert(path.to_path_buf(), Arc::new(data));
        }
        if let Ok(mut missing) = remote.missing.lock() {
            missing.retain(|known| known != path);
        }
    }
}

/// Font files asked for but not provided yet (remote registry), oldest first.
pub fn take_missing() -> Vec<PathBuf> {
    REMOTE
        .get()
        .and_then(|remote| remote.missing.lock().ok().map(|mut missing| std::mem::take(&mut *missing)))
        .unwrap_or_default()
}

static REGISTRY: OnceLock<FontRegistry> = OnceLock::new();

/// Set the bundled font folder (web/fonts) before the first `registry()` call; the scan runs
/// once. Returns false when the registry was already built.
pub fn init(bundled_dir: &Path) -> bool {
    let mut fresh = false;
    REGISTRY.get_or_init(|| {
        fresh = true;
        FontRegistry::scan(bundled_dir, &scan_dirs(bundled_dir))
    });
    fresh
}

/// The process-wide registry (scans with the repository's web/fonts if `init` was not called).
pub fn registry() -> &'static FontRegistry {
    REGISTRY.get_or_init(|| {
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/fonts");
        FontRegistry::scan(&bundled, &scan_dirs(&bundled))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/fonts")
    }

    #[test]
    fn bundled_fonts_are_listed_first_and_variable_fonts_skipped() {
        let registry = FontRegistry::scan(&bundled_dir(), &[]);
        assert!(registry.bundled.len() >= 20);
        assert!(registry.get("Noto Sans SC").is_none(), "variable fonts stay browser-only");
        let xiaowei = registry.get("ZCOOL XiaoWei").expect("bundled family");
        assert!(xiaowei.bundled && xiaowei.regular.is_some());
        let list = registry.font_list();
        assert!(list.iter().take_while(|(_, family)| family.bundled).count() == list.len());
    }

    #[test]
    fn freetype_names_turn_non_ascii_into_question_marks() {
        let path = bundled_dir().join("ZCOOLXiaoWei-Regular.ttf");
        let data = std::fs::read(path).unwrap();
        let (family, style) = face_names(&data, 0).unwrap();
        // Pillow reports ('?????', '??') too: the bundled names come from fonts.json instead.
        assert_eq!(family.as_deref(), Some("?????"));
        assert_eq!(style.as_deref(), Some("??"));
    }

    #[test]
    fn labels() {
        assert_eq!(font_label("SimHei"), Some("黑体"));
        assert_eq!(font_label("Arial"), None);
    }
}
