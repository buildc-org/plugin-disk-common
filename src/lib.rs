pub use buildc_plugin::message::{Map, Value};
pub use buildc_plugin::{Error, Runner, Ui};

use buildc_plugin::options;
use std::process::ExitCode;

use std::path::PathBuf;

const GIB: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Qcow2,
    Raw,
    Iso,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Qcow2 => "qcow2",
            Self::Raw => "raw",
            Self::Iso => "iso",
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Request {
    pub kind: Kind,
    pub target: String,
    pub target_image: String,
    pub filesystem: Option<String>,
    pub bootloader: Option<String>,
    pub composefs: bool,
    pub published_image: Option<String>,
    pub size: Option<u64>,
}

impl Request {
    pub fn from_options(map: &Map<String, Value>) -> Result<Self, String> {
        let text = |name: &str| options::text(map, name);
        let required = |name: &str| options::required(map, name);
        let kind = match required("type")?.as_str() {
            "qcow2" => Kind::Qcow2,
            "raw" => Kind::Raw,
            "iso" => Kind::Iso,
            other => {
                return Err(format!(
                    "`{other}` is no disk image type; the types are qcow2, raw and iso"
                ))
            }
        };
        Ok(Self {
            kind,
            target: required("target")?,
            target_image: required("target-image")?,
            filesystem: text("filesystem")?,
            bootloader: text("bootloader")?,
            // buildc sends every install answer as a string.
            composefs: text("composefs")?.as_deref() == Some("true"),
            published_image: text("published-image")?,
            size: text("size")?.map(|size| given_size(&size)).transpose()?,
        })
    }

    pub fn out_dir(&self) -> PathBuf {
        PathBuf::from("/repo/out").join(&self.target)
    }
}

pub fn image_store() -> Result<String, Error> {
    std::env::var("BUILDC_IMAGE_STORE").map_err(|_| {
        Error::Failed(
            "buildc set no BUILDC_IMAGE_STORE. The backend reads the target image from that store."
                .into(),
        )
    })
}

pub fn main<U: FnOnce() + Send + 'static>(
    undo: impl FnOnce(&Request) -> U,
    build: impl FnOnce(&Request, &Runner, &mut Ui) -> Result<(), Error>,
) -> ExitCode {
    let connected = Ui::connect().and_then(|ui| Ok((Request::from_options(ui.options())?, ui)));
    let (request, mut ui) = match connected {
        Ok(connected) => connected,
        Err(err) => {
            eprintln!("disk: {err}");
            return ExitCode::FAILURE;
        }
    };
    let held = match held_output(&request, &mut ui) {
        Ok(held) => held,
        Err(err) => {
            eprintln!("disk: {err}");
            return ExitCode::FAILURE;
        }
    };
    let runner = Runner::new(&ui, undo(&request));
    let built = build(&request, &runner, &mut ui);
    let code = runner.exit_code(built, "disk");
    drop(held);
    code
}

/// The cleanup of a cancelled run can outlive buildc's wait for it.
/// A later run on the same target waits for that cleanup because both use the target's output folder.
fn held_output(request: &Request, ui: &mut Ui) -> Result<std::fs::File, Error> {
    let dir = request.out_dir();
    let failed =
        |err: std::io::Error| Error::Failed(format!("could not lock {}: {err}", dir.display()));
    std::fs::create_dir_all(&dir).map_err(failed)?;
    let held = std::fs::File::open(&dir).map_err(failed)?;
    match held.try_lock() {
        Ok(()) => return Ok(held),
        Err(std::fs::TryLockError::WouldBlock) => {}
        Err(std::fs::TryLockError::Error(err)) => return Err(failed(err)),
    }
    ui.note(&format!(
        "waiting for an earlier disk build of `{}` to finish",
        request.target
    ))?;
    // A cancel during the wait ends the program at once because the run has changed nothing yet.
    ui.on_cancel(|| {});
    held.lock().map_err(failed)?;
    Ok(held)
}

fn given_size(size: &str) -> Result<u64, String> {
    size.strip_suffix('G')
        .filter(|gib| {
            !gib.starts_with('0') && !gib.is_empty() && gib.bytes().all(|b| b.is_ascii_digit())
        })
        .and_then(|gib| gib.parse::<u64>().ok())
        .and_then(|gib| gib.checked_mul(GIB))
        .ok_or_else(|| format!("--size {size} is no whole number of gigabytes such as 40G"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(pairs: &[(&str, &str)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), Value::from(*value)))
            .collect()
    }

    #[test]
    fn an_empty_or_absent_value_reads_as_absent() {
        let request = Request::from_options(&options(&[
            ("type", "qcow2"),
            ("target", "web"),
            ("target-image", "localhost/web:latest"),
            ("published-image", ""),
        ]))
        .expect("the three required options are present");
        assert_eq!(
            (request.published_image, request.filesystem, request.size),
            (None, None, None)
        );
    }

    #[test]
    fn the_output_folder_and_the_type_name_follow_the_request() {
        let request = Request::from_options(&options(&[
            ("type", "iso"),
            ("target", "web"),
            ("target-image", "img"),
        ]))
        .expect("the three required options are present");
        assert_eq!(
            (request.out_dir(), request.kind.name()),
            (PathBuf::from("/repo/out/web"), "iso")
        );
    }

    #[test]
    fn a_missing_target_is_refused() {
        assert!(
            Request::from_options(&options(&[("type", "raw"), ("target-image", "img")])).is_err()
        );
    }

    #[test]
    fn a_given_size_is_a_whole_number_of_gigabytes() {
        assert_eq!(given_size("40G"), Ok(42_949_672_960));
        for wrong in ["40", "040G", "G", "4.5G", "-1G", "40g"] {
            assert!(given_size(wrong).is_err(), "{wrong} passed");
        }
    }

    #[test]
    fn composefs_is_on_only_when_buildc_sends_true() {
        let mut pairs = vec![("type", "raw"), ("target", "web"), ("target-image", "img")];
        pairs.push(("composefs", "true"));
        assert!(
            Request::from_options(&options(&pairs))
                .expect("valid")
                .composefs
        );
        pairs.pop();
        assert!(
            !Request::from_options(&options(&pairs))
                .expect("valid")
                .composefs
        );
    }
}
