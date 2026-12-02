use ropey::Rope;
use std::{
    fs::{self, OpenOptions},
    io::{self, BufWriter, Write},
    path::Path,
};

/// Copie figée du document, à écrire hors du thread de l'interface.
pub struct Snapshot {
    pub(crate) rope: Rope,
    pub(crate) state: u64,
}

impl Snapshot {
    pub fn state(&self) -> u64 {
        self.state
    }

    /// Écrit à côté puis renomme : le fichier d'origine reste intact en cas d'échec.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        // Suivre les liens symboliques au lieu de les remplacer.
        let target = match fs::canonicalize(path) {
            Ok(target) => target,
            Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
            Err(error) => return Err(error),
        };
        let permissions = fs::metadata(&target).ok().map(|m| m.permissions());
        if permissions.as_ref().is_some_and(|p| p.readonly()) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "fichier en lecture seule"));
        }
        let name = target
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "nom de fichier invalide"))?;
        let mut temp_name = std::ffi::OsString::from(".");
        temp_name.push(name);
        temp_name.push(format!(".klakcode-{}", std::process::id()));
        let temp = target.with_file_name(temp_name);

        let file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
        let result = (|| {
            let mut writer = BufWriter::new(file);
            self.rope.write_to(&mut writer)?;
            writer.flush()?;
            let file = writer.into_inner().map_err(|e| e.into_error())?;
            if let Some(permissions) = permissions {
                file.set_permissions(permissions)?;
            }
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &target)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}
