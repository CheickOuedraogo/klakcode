//! Index des polices système, gardé en cache entre deux lancements.
//!
//! Sans lui, chaque démarrage ouvre et analyse toutes les polices installées : environ
//! 1,5 s à froid pour un millier de fichiers. Le cache est relu tant qu'aucun dossier
//! de polices n'a changé ; sinon les polices sont réanalysées et le cache réécrit.

use cosmic_text::fontdb::{self, Database, FaceInfo, Language, Source, Stretch, Style, Weight};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

const MAGIC: &[u8] = b"gpui-font-index-1\n";

pub(super) fn system_fonts() -> Database {
    let path = cache_path();
    if let Some(db) = path.as_deref().and_then(|path| read(path).ok().flatten()) {
        crate::startup_trace("polices : index en cache");
        return db;
    }
    let mut db = Database::new();
    db.load_system_fonts();
    crate::startup_trace("polices : analyse complète");
    if let Some(path) = path {
        if let Err(error) = write(&path, &db) {
            log::warn!("impossible d'écrire l'index des polices {path:?}: {error}");
        }
    }
    db
}

fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("gpui").join("font-index"))
}

/// Dossiers dont la date change quand une police est ajoutée ou retirée :
/// celui de chaque fichier et son parent (nouveau sous-dossier de polices).
fn watched_dirs(db: &Database) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::new();
    for face in db.faces() {
        if let Some(path) = face_path(face) {
            dirs.extend(path.ancestors().skip(1).take(2).map(Path::to_owned));
        }
    }
    dirs
}

fn face_path(face: &FaceInfo) -> Option<&Path> {
    match &face.source {
        Source::File(path) | Source::SharedFile(path, _) => Some(path),
        Source::Binary(_) => None,
    }
}

fn modified(path: &Path) -> io::Result<Duration> {
    let modified = fs::metadata(path)?.modified()?;
    Ok(modified.duration_since(UNIX_EPOCH).unwrap_or_default())
}

fn write(path: &Path, db: &Database) -> io::Result<()> {
    let mut out = Vec::with_capacity(256 * 1024);
    out.extend_from_slice(MAGIC);
    let dirs = watched_dirs(db);
    put_u32(&mut out, dirs.len() as u32);
    for dir in &dirs {
        put_bytes(&mut out, dir.as_os_str().as_bytes());
        put_duration(&mut out, modified(dir)?);
    }
    let faces: Vec<_> = db.faces().filter_map(|f| Some((f, face_path(f)?))).collect();
    put_u32(&mut out, faces.len() as u32);
    for (face, file) in faces {
        put_bytes(&mut out, file.as_os_str().as_bytes());
        put_u32(&mut out, face.index);
        put_u32(&mut out, face.families.len() as u32);
        for (name, language) in &face.families {
            put_bytes(&mut out, name.as_bytes());
            out.push(u8::from(*language == Language::English_UnitedStates));
        }
        put_bytes(&mut out, face.post_script_name.as_bytes());
        out.push(match face.style {
            Style::Normal => 0,
            Style::Italic => 1,
            Style::Oblique => 2,
        });
        out.extend_from_slice(&face.weight.0.to_le_bytes());
        out.push(face.stretch.to_number() as u8);
        out.push(u8::from(face.monospaced));
    }

    // Écrit à côté puis renomme : un lancement concurrent ne lit jamais un fichier partiel.
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".font-index-{}", std::process::id()));
    let result = fs::File::create(&temp)
        .and_then(|mut file| file.write_all(&out))
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        fs::remove_file(&temp).ok();
    }
    result
}

/// `Ok(None)` : pas de cache, ou un cache périmé.
fn read(path: &Path) -> io::Result<Option<Database>> {
    let mut data = Vec::new();
    match fs::File::open(path) {
        Ok(mut file) => file.read_to_end(&mut data)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(mut input) = data.strip_prefix(MAGIC) else { return Ok(None) };
    let input = &mut input;
    for _ in 0..get_u32(input)? {
        let dir = get_path(input)?;
        let stamp = get_duration(input)?;
        if modified(&dir).ok() != Some(stamp) {
            return Ok(None);
        }
    }
    let mut db = Database::new();
    for _ in 0..get_u32(input)? {
        let file = get_path(input)?;
        let index = get_u32(input)?;
        let families = (0..get_u32(input)?)
            .map(|_| {
                let name = get_string(input)?;
                let english = get_u8(input)? == 1;
                Ok((name, if english { Language::English_UnitedStates } else { Language::Unknown }))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let post_script_name = get_string(input)?;
        let style = match get_u8(input)? {
            1 => Style::Italic,
            2 => Style::Oblique,
            _ => Style::Normal,
        };
        let weight = Weight(u16::from_le_bytes([get_u8(input)?, get_u8(input)?]));
        let stretch = stretch(get_u8(input)?);
        let monospaced = get_u8(input)? == 1;
        db.push_face_info(FaceInfo {
            id: fontdb::ID::dummy(),
            source: Source::File(file),
            index,
            families,
            post_script_name,
            style,
            weight,
            stretch,
            monospaced,
        });
    }
    if !input.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(db))
}

fn stretch(number: u8) -> Stretch {
    match number {
        1 => Stretch::UltraCondensed,
        2 => Stretch::ExtraCondensed,
        3 => Stretch::Condensed,
        4 => Stretch::SemiCondensed,
        6 => Stretch::SemiExpanded,
        7 => Stretch::Expanded,
        8 => Stretch::ExtraExpanded,
        9 => Stretch::UltraExpanded,
        _ => Stretch::Normal,
    }
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

fn put_duration(out: &mut Vec<u8>, duration: Duration) {
    out.extend_from_slice(&duration.as_secs().to_le_bytes());
    put_u32(out, duration.subsec_nanos());
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> io::Result<&'a [u8]> {
    if input.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let (head, rest) = input.split_at(len);
    *input = rest;
    Ok(head)
}

fn get_u8(input: &mut &[u8]) -> io::Result<u8> {
    Ok(take(input, 1)?[0])
}

fn get_u32(input: &mut &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into().unwrap()))
}

fn get_bytes<'a>(input: &mut &'a [u8]) -> io::Result<&'a [u8]> {
    let len = get_u32(input)? as usize;
    take(input, len)
}

fn get_path(input: &mut &[u8]) -> io::Result<PathBuf> {
    Ok(PathBuf::from(std::ffi::OsString::from_vec(get_bytes(input)?.to_vec())))
}

fn get_string(input: &mut &[u8]) -> io::Result<String> {
    String::from_utf8(get_bytes(input)?.to_vec()).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn get_duration(input: &mut &[u8]) -> io::Result<Duration> {
    let secs = u64::from_le_bytes(take(input, 8)?.try_into().unwrap());
    Ok(Duration::new(secs, get_u32(input)?))
}

fn summary(db: &Database) -> Vec<String> {
    let mut faces: Vec<_> = db
        .faces()
        .map(|f| {
            let families: Vec<_> = f.families.iter().map(|(n, _)| n.as_str()).collect();
            format!(
                "{:?} {} {:?} {} {:?} {} {} {}",
                face_path(f),
                f.index,
                families,
                f.post_script_name,
                f.style,
                f.weight.0,
                f.stretch.to_number(),
                f.monospaced
            )
        })
        .collect();
    faces.sort();
    faces
}

/// Vérifie que l'index relu décrit exactement les polices analysées, et qu'un
/// dossier modifié ou un fichier tronqué l'invalide. Appelé par les tests de KlakCode.
pub(crate) fn self_test() -> Result<(), String> {
    let mut db = Database::new();
    db.load_system_fonts();
    if db.len() == 0 {
        return Err("aucune police système".into());
    }
    let path = std::env::temp_dir().join(format!("gpui-font-index-test-{}", std::process::id()));
    let result = (|| {
        write(&path, &db).map_err(|e| e.to_string())?;
        let cached = read(&path).map_err(|e| e.to_string())?.ok_or("cache jugé périmé")?;
        if summary(&cached) != summary(&db) {
            return Err("l'index relu diffère de l'analyse".into());
        }
        let mut data = fs::read(&path).map_err(|e| e.to_string())?;
        let first_dir = watched_dirs(&db).first().map_or(0, |d| d.as_os_str().len());
        data[MAGIC.len() + 4 + 4 + first_dir] ^= 1;
        fs::write(&path, &data).map_err(|e| e.to_string())?;
        if !matches!(read(&path), Ok(None)) {
            return Err("un dossier modifié n'invalide pas l'index".into());
        }
        fs::write(&path, &data[..data.len() / 2]).map_err(|e| e.to_string())?;
        if matches!(read(&path), Ok(Some(_))) {
            return Err("un index tronqué est accepté".into());
        }
        Ok(())
    })();
    fs::remove_file(&path).ok();
    result
}
