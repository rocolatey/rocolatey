use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub mod client_tls;
pub mod local;
pub mod nuget2;
pub mod nuget3;
pub mod pin;
pub mod remote;
pub mod roco_server;
pub mod semver;
use crate::println_verbose;

#[derive(Debug, Serialize, Deserialize)]
pub enum NuspecTag {
    Null,
    Id,
    Version,
    Dependency,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum FeedType {
    Unknown,
    LocalFileSystem,
    NuGetV2,
    NuGetV3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub version: String,
    pub pinned: bool,
    pub dependencies: Option<Vec<Package>>,
}

impl Package {
    pub fn new(id: &str) -> Self {
        Package {
            id: id.to_string(),
            version: String::new(),
            pinned: false,
            dependencies: None,
        }
    }
    // access all the members via getters (immutable refs + copies only)
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn pinned(&self) -> bool {
        self.pinned
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feed {
    pub name: String,
    pub url: String,
    pub credential: Option<Credential>,
    pub proxy: Option<ProxySettings>,
    pub disabled: bool,
    pub certificate: Option<String>,
    pub bypass_proxy: bool,
    pub self_service: bool,
    pub admin_only: bool,
    pub priority: i64,
    pub feed_type: FeedType,
    pub service_index: Option<nuget3::NuGetV3Index>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            name: String::new(),
            url: String::new(),
            credential: None,
            proxy: None,
            disabled: false,
            certificate: None,
            bypass_proxy: false,
            self_service: false,
            admin_only: false,
            priority: 0,
            feed_type: FeedType::Unknown,
            service_index: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    pub user: String,
    pub pass: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxySettings {
    pub url: String,
    pub credential: Option<Credential>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutdatedInfo {
    pub id: String,
    pub local_version: String,
    pub remote_version: String,
    pub pinned: bool,
    pub outdated: bool,
    pub exists_on_remote: bool,
}

fn xml_attribs_to_map(
    attrs: &mut quick_xml::events::attributes::Attributes,
) -> HashMap<String, String> {
    attrs
        .map(|a| {
            let a = a.unwrap();
            (
                String::from_utf8(Vec::from(a.key.as_ref())).unwrap(),
                String::from_utf8(Vec::from(a.value)).unwrap(),
            )
        })
        .collect::<HashMap<String, String>>()
}

fn attrib_bool(attrib_map: &HashMap<String, String>, key: &str) -> bool {
    // Chocolatey writes camelCase attributes (bypassProxy, selfService, adminOnly),
    // but accept snake_case too for hand-edited/legacy configs.
    let snake_case = key.chars().fold(String::new(), |mut acc, c| {
        if c.is_ascii_uppercase() {
            acc.push('_');
            acc.push(c.to_ascii_lowercase());
        } else {
            acc.push(c);
        }
        acc
    });
    attrib_map
        .get(key)
        .or_else(|| attrib_map.get(&snake_case))
        .map(|v| v == "true")
        .unwrap_or(false)
}

fn get_feed_from_source_attribs(
    attrs: &mut quick_xml::events::attributes::Attributes,
) -> Option<Feed> {
    let attrib_map = xml_attribs_to_map(attrs);

    let disabled = attrib_bool(&attrib_map, "disabled");

    let name = attrib_map.get("id").unwrap();
    let url = attrib_map.get("value").unwrap();
    let user = attrib_map.get("user");
    let password = attrib_map.get("password");

    println_verbose(&format!(
        "feed '{}' -> '{}' | disabled: {}",
        name, url, disabled
    ));

    // NOTE: don't need to decrypt when feed is disabled anyway
    let cred = match !disabled && user.is_some() && password.is_some() {
        true => Some(Credential {
            user: user.unwrap().clone(),
            pass: decrypt_choco_config_string(password.unwrap()),
        }),
        false => None,
    };

    Some(Feed {
        name: name.clone(),
        url: url.clone(),
        credential: cred,
        proxy: None,
        disabled,
        feed_type: FeedType::Unknown,
        service_index: None,
        certificate: attrib_map.get("certificate").cloned(),
        bypass_proxy: attrib_bool(&attrib_map, "bypassProxy"),
        self_service: attrib_bool(&attrib_map, "selfService"),
        admin_only: attrib_bool(&attrib_map, "adminOnly"),
        priority: match attrib_map.get("priority") {
            Some(c) => c.parse::<i64>().unwrap_or(0),
            None => 0,
        },
    })
}

fn get_config_settings_from_attribs(
    config_settings: &mut HashMap<String, String>,
    attrs: &mut quick_xml::events::attributes::Attributes,
) {
    let attrib_map = xml_attribs_to_map(attrs);
    if let Some(val) = attrib_map.get("value") {
        if let Some(key) = attrib_map.get("key") {
            config_settings.insert(key.clone(), val.clone());
        }
    }
}

fn get_chocolatey_dir() -> Result<String, std::env::VarError> {
    let key = "ChocolateyInstall";
    match std::env::var(key) {
        Ok(val) => Ok(val),
        Err(e) => {
            anstream::eprintln!("failed to get choco dir 'ChocolateyInstall': {}", e);
            ::std::process::exit(1)
        }
    }
}

pub fn get_choco_sources() -> Result<Vec<Feed>, std::io::Error> {
    let mut sources = Vec::new();
    let choco_dir = get_chocolatey_dir().expect("failed to get choco dir");
    let mut cfg_dir = PathBuf::from(choco_dir);
    cfg_dir.push("config/chocolatey.config");

    println_verbose(&format!("parse '{}'", cfg_dir.to_str().unwrap()));
    let mut config_settings: HashMap<String, String> = HashMap::new();

    for entry in glob::glob(&cfg_dir.to_string_lossy()).expect("Failed to read glob pattern") {
        match entry {
            Ok(path) => {
                let mut reader = Reader::from_file(path).expect("failed to init xml reader");
                reader.trim_text(true);
                let mut buf = Vec::new();
                loop {
                    match reader.read_event_into(&mut buf) {
                        Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                            b"source" => {
                                sources.push(get_feed_from_source_attribs(&mut e.attributes()));
                            }
                            b"add" => {
                                get_config_settings_from_attribs(
                                    &mut config_settings,
                                    &mut e.attributes(),
                                );
                            }
                            _ => {}
                        },
                        Ok(Event::Start(ref e)) => match e.name().as_ref() {
                            b"source" => {
                                sources.push(get_feed_from_source_attribs(&mut e.attributes()));
                            }
                            b"add" => {
                                get_config_settings_from_attribs(
                                    &mut config_settings,
                                    &mut e.attributes(),
                                );
                            }
                            _ => {}
                        },
                        Ok(Event::Eof) => break,
                        _ => (),
                    }
                    buf.clear();
                }
            }
            Err(e) => anstream::println!("{:?}", e),
        }
    }
    // anstream::println!("{:#?}", config_settings);
    let proxy_config = match config_settings.get("proxy") {
        Some(proxy_url) => match proxy_url.is_empty() {
            true => None,
            false => Some(ProxySettings {
                url: proxy_url.clone(),
                credential: config_settings
                    .get("proxyUser")
                    .map(|proxy_user| Credential {
                        user: proxy_user.clone(),
                        pass: match config_settings.get("proxyPassword") {
                            Some(proxy_pass) => decrypt_choco_config_string(proxy_pass),
                            None => String::new(),
                        },
                    }),
            }),
        },
        None => None,
    };

    let mut sources_with_proxy = Vec::new();
    for mut feed in sources.into_iter().flatten() {
        feed.proxy = proxy_config.clone();
        sources_with_proxy.push(feed);
    }
    Ok(sources_with_proxy)
}

fn decrypt_choco_config_string(encrypted: &str) -> String {
    /*
    fn decrypt_choco_config_string(encrypted: &str) -> String {
        println_verbose(&format!("decypher '{}'", encrypted));

        // Convert the encrypted base64 string to bytes
        let encrypted_bytes = base64::decode(encrypted).expect("Failed to decode base64 string");

        // Create a DATA_BLOB for the encrypted data
        let mut encrypted_blob = DATA_BLOB {
            cbData: encrypted_bytes.len() as u32,
            pbData: encrypted_bytes.as_ptr() as *mut u8,
        };

        // Create an empty DATA_BLOB for the decrypted data
        let mut decrypted_blob = DATA_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        // Convert the optional entropy string to bytes
        let entropy = CString::new("Chocolatey").expect("Failed to create CString");
        let mut entropy_blob = DATA_BLOB {
            cbData: entropy.as_bytes().len() as u32,
            pbData: entropy.as_ptr() as *mut u8,
        };

        // Call CryptUnprotectData to decrypt the data
        let result = unsafe {
            CryptUnprotectData(
                &mut encrypted_blob,
                null_mut(),
                &mut entropy_blob,
                null_mut(),
                null_mut(),
                0,
                &mut decrypted_blob,
            )
        };

        if result == ERROR_SUCCESS {
            // Convert the decrypted data to a string
            let decrypted_bytes = unsafe {
                std::slice::from_raw_parts(decrypted_blob.pbData, decrypted_blob.cbData as usize)
            };
            let decrypted_string = String::from_utf8_lossy(decrypted_bytes).to_string();

            // Free the decrypted data
            unsafe {
                winapi::um::winbase::LocalFree(decrypted_blob.pbData as *mut _);
            }

            decrypted_string
        } else {
            panic!("Failed to decrypt data");
        }
    }
    */
    if encrypted.trim().is_empty() {
        return String::new();
    }
    println_verbose(&format!("decypher '{}'", encrypted));
    // NOTE: keep this script compatible with Windows PowerShell 5.1 (.NET Framework):
    // - [System.IO.Stream] is abstract, so `[System.IO.Stream]::new(...)` is invalid.
    // - `Stream.ReadAllBytes()` only exists in .NET Core 3.0+/.NET 5+, not in
    //   .NET Framework that ships with powershell.exe.
    // Read the base64 payload from stdin via [Console]::In so it never becomes
    // part of the PowerShell command line (avoids injection/shell quoting issues).
    let pwsh_script = "$ErrorActionPreference='Stop';\
Add-Type -AssemblyName System.Security;\
[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false);\
$enc=[Console]::In.ReadToEnd().Trim();\
$bytes=[System.Convert]::FromBase64String($enc);\
$entropy=[System.Text.UTF8Encoding]::UTF8.GetBytes('Chocolatey');\
try{$plain=[System.Security.Cryptography.ProtectedData]::Unprotect($bytes,$entropy,[System.Security.Cryptography.DataProtectionScope]::LocalMachine)}\
catch{$plain=[System.Security.Cryptography.ProtectedData]::Unprotect($bytes,$entropy,[System.Security.Cryptography.DataProtectionScope]::CurrentUser)};\
[System.Text.UTF8Encoding]::UTF8.GetString($plain)";
    let mut chdec = match std::process::Command::new("powershell.exe")
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-Command")
        .arg(pwsh_script)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            anstream::eprintln!("failed to spawn powershell for decryption: {}", e);
            return String::new();
        }
    };
    // Write encrypted value via stdin; dropping the handle closes stdin so ReadToEnd returns.

    use std::io::Write;
    if let Some(mut stdin) = chdec.stdin.take() {
        if let Err(e) = stdin.write_all(encrypted.as_bytes()) {
            anstream::eprintln!(
                "failed to send config value to powershell for decryption: {}",
                e
            );
        }
    }
    let output = match chdec.wait_with_output() {
        Ok(output) => output,
        Err(e) => {
            anstream::eprintln!("failed to run powershell for decryption: {}", e);
            return String::new();
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anstream::eprintln!(
            "failed to decrypt Chocolatey config value: {}",
            stderr.trim()
        );
        return String::new();
    }
    // the script writes no trailing newline; only strip line endings so passwords keep their spaces
    let decrypted = String::from_utf8_lossy(&output.stdout);
    decrypted.trim_end_matches(['\r', '\n']).to_string()
}

#[cfg(test)]
mod tests {

    use super::*;
    //NOTE: ChocolateyInstall, RocolateyTestRoot env-vars needs to be set in via Cargo [env]

    #[test]
    fn get_chocolatey_dir_test() {
        // env:ChocolateyInstall will be set by cargo [env]
        assert!(get_chocolatey_dir().is_ok());
    }

    #[test]
    fn attrib_bool_accepts_chocolatey_attribute_casing() {
        let mut attrs = HashMap::new();
        attrs.insert("bypassProxy".to_string(), "true".to_string());
        attrs.insert("selfService".to_string(), "true".to_string());
        attrs.insert("adminOnly".to_string(), "false".to_string());

        assert!(attrib_bool(&attrs, "bypassProxy"));
        assert!(attrib_bool(&attrs, "selfService"));
        assert!(!attrib_bool(&attrs, "adminOnly"));
        assert!(!attrib_bool(&attrs, "missing"));
    }

    #[test]
    fn attrib_bool_accepts_snake_case_attributes() {
        let mut attrs = HashMap::new();
        attrs.insert("bypass_proxy".to_string(), "true".to_string());

        assert!(attrib_bool(&attrs, "bypassProxy"));
    }

    #[tokio::test]
    async fn get_choco_sources_test() {
        let sources = get_choco_sources();
        assert!(sources.is_ok());
        let sources = sources.unwrap();
        sources.iter().for_each(|s| {
            assert!(!s.name.is_empty());
            assert!(!s.url.is_empty());
        });

        let choco_source: &Feed = sources.iter().find(|s| s.name == "chocolatey").unwrap();

        assert_eq!(choco_source.name, "chocolatey");
        let normalized_choco_url = choco_source.url.trim_end_matches('/');
        assert_eq!(normalized_choco_url, "https://chocolatey.org/api/v2");
        assert_eq!(choco_source.priority, 101);
        assert!(!choco_source.admin_only);
        assert!(!choco_source.bypass_proxy);
        assert_eq!(choco_source.certificate, None);
        assert!(choco_source.credential.is_none());
        // the FeedType is only evaluated when needed/actually used
        assert_eq!(choco_source.feed_type, FeedType::Unknown);
        // TODO: verify choco_source.evaluate_feed_type works correctly
    }
}
