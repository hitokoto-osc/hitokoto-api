//! Process-only opt-in. Treat undecodable values as invalid, not missing.
#[derive(Default)]
pub(crate) struct ObservationEnv {
    pub enabled: Option<String>,
    pub port: Option<String>,
    exporter: Option<String>,
    rate: Option<String>,
    disabled: Option<String>,
    headers: bool,
}

impl ObservationEnv {
    pub fn capture() -> Self {
        fn get(name: &str) -> Option<String> {
            std::env::var_os(name).map(|s| s.into_string().unwrap_or_default())
        }
        if [
            "HITOKOTO_TELEMETRY__DEBUG",
            "HITOKOTO_TELEMETRY__ERROR",
            "HITOKOTO_TELEMETRY__PERFORMANCE",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some())
        {
            eprintln!(
                "HITOKOTO_TELEMETRY__DEBUG, HITOKOTO_TELEMETRY__ERROR and HITOKOTO_TELEMETRY__PERFORMANCE are deprecated and ignored"
            );
        }
        Self {
            enabled: get("HITOKOTO_MANAGEMENT__ENABLED"),
            port: get("HITOKOTO_MANAGEMENT__PORT"),
            exporter: get("HITOKOTO_TELEMETRY__EXPORTER"),
            rate: get("HITOKOTO_TELEMETRY__SAMPLE_RATE"),
            disabled: get("OTEL_SDK_DISABLED"),
            headers: [
                "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
                "OTEL_EXPORTER_OTLP_HEADERS",
            ]
            .iter()
            .any(|k| std::env::var_os(k).is_some()),
        }
    }

    pub fn sample_rate(&self) -> Option<f64> {
        match self.exporter.as_deref()? {
            "off" => return None,
            "otlp" => {}
            _ => {
                eprintln!("invalid HITOKOTO_TELEMETRY__EXPORTER; tracing disabled");
                return None;
            }
        }
        if let Some(s) = &self.disabled {
            if s.eq_ignore_ascii_case("true") {
                return None;
            }
            if !s.eq_ignore_ascii_case("false") {
                eprintln!("invalid OTEL_SDK_DISABLED; tracing disabled");
                return None;
            }
        }
        if self.headers {
            eprintln!("OTLP header overrides are not allowed; tracing disabled");
            return None;
        }
        match self.rate.as_deref().unwrap_or("0.01").parse::<f64>() {
            Ok(0.) => None,
            Ok(rate) if (0.0..=1.0).contains(&rate) => Some(rate),
            _ => {
                eprintln!("invalid HITOKOTO_TELEMETRY__SAMPLE_RATE; tracing disabled");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ObservationEnv;
    #[test]
    fn explicit_export_and_valid_rate_required() {
        let mut cfg = ObservationEnv::default();
        assert!(cfg.sample_rate().is_none());
        cfg.exporter = Some("otlp".into());
        assert_eq!(cfg.sample_rate(), Some(0.01));
        for value in ["0", "inf", "NaN", "-1", "1.001", "bad"] {
            cfg.rate = Some(value.into());
            assert!(cfg.sample_rate().is_none());
        }
        cfg.rate = Some("1".into());
        assert_eq!(cfg.sample_rate(), Some(1.));
        cfg.headers = true;
        assert!(cfg.sample_rate().is_none());
        cfg.headers = false;
        cfg.disabled = Some("TRUE".into());
        assert!(cfg.sample_rate().is_none());
    }
}
