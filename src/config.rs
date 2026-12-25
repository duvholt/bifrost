use camino::Utf8Path;
use config::{Config, ConfigError};

pub use bifrost_api::config::*;

pub fn parse(filename: &Utf8Path) -> Result<AppConfig, ConfigError> {
    let settings = Config::builder()
        .set_default("bifrost.state_file", "state.yaml")?
        .set_default("bifrost.cert_file", "cert.pem")?
        .set_default("bridge.http_port", 80)?
        .set_default("bridge.https_port", 443)?
        .set_default("bridge.entm_port", 2100)?
        .set_default("bridge.entm_cookie_exchange", true)?
        .add_source(config::File::with_name(filename.as_str()))
        .build()?;

    settings.try_deserialize()
}

#[cfg(test)]
mod tests {
    use camino::Utf8Path;

    use super::parse;

    #[test]
    fn segment_binning_is_on_unless_configured() {
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/config.example.yaml");
        let config = parse(Utf8Path::new(example)).unwrap();

        assert!(config.bifrost.entertainment_segment_binning);
    }
}
