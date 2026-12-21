use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;

/// Reads `<Config><ApiKey>...</ApiKey></Config>` from Prowlarr `config.xml`.
pub fn read_servarr_api_key(config_xml_path: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(config_xml_path).ok()?;
    parse_servarr_api_key_xml(&raw)
}

pub fn parse_servarr_api_key_xml(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    reader.config_mut().trim_text(true);

    let mut in_config = false;
    let mut in_api_key = false;
    let mut depth: usize = 0;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                depth += 1;
                let name = e.name();
                if depth == 1 && name.as_ref().eq_ignore_ascii_case(b"Config") {
                    in_config = true;
                } else if in_config && depth == 2 && name.as_ref().eq_ignore_ascii_case(b"ApiKey") {
                    in_api_key = true;
                }
            }
            Ok(Event::Text(t)) if in_api_key => {
                let text = t.unescape().ok()?.trim().to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                if in_api_key && depth == 2 && name.as_ref().eq_ignore_ascii_case(b"ApiKey") {
                    in_api_key = false;
                } else if in_config && depth == 1 && name.as_ref().eq_ignore_ascii_case(b"Config") {
                    in_config = false;
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prowlarr_config_xml() {
        let xml = r#"
        <Config>
          <BindAddress>*</BindAddress>
          <Port>9696</Port>
          <ApiKey>abc123def456</ApiKey>
        </Config>
        "#;
        assert_eq!(
            parse_servarr_api_key_xml(xml).as_deref(),
            Some("abc123def456")
        );
    }
}
