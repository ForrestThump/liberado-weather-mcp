use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WeatherError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Location not found: {0}")]
    NotFound(String),
    #[error("API error: {0}")]
    Api(String),
}

// ---------------------------------------------------------------------------
// Geocoding
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct GeocodingResponse {
    results: Option<Vec<GeocodingResult>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GeocodingResult {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub country: Option<String>,
    pub admin1: Option<String>,
}

impl GeocodingResult {
    pub fn display_name(&self) -> String {
        match (&self.admin1, &self.country) {
            (Some(a), Some(c)) => format!("{}, {}, {}", self.name, a, c),
            (None, Some(c)) => format!("{}, {}", self.name, c),
            _ => self.name.clone(),
        }
    }
}

/// Split a free-form location into a bare city (open-meteo's geocoder only matches on that) and
/// lower-cased admin/country hints. `"Mesa, Arizona"` → `("Mesa", ["arizona"])`; `"London"` →
/// `("London", [])`. The model naturally sends "City, State", which the raw `name=` param rejects
/// outright — so we search by the city and disambiguate with the hints.
fn parse_location(location: &str) -> (&str, Vec<String>) {
    let mut parts = location.split(',').map(str::trim).filter(|p| !p.is_empty());
    let city = parts.next().unwrap_or_else(|| location.trim());
    let hints = parts.map(|p| p.to_lowercase()).collect();
    (city, hints)
}

/// Choose the best geocoding candidate: prefer one whose `admin1` or `country` matches any hint
/// (either direction of `contains`, so "Arizona" matches the hint "arizona"); otherwise fall back to
/// the first result, which open-meteo returns population-sorted (so bare "Mesa" or an unmatched
/// abbreviation like "AZ" still lands on the largest Mesa). `None` only when there are no candidates.
fn pick_result(results: Vec<GeocodingResult>, hints: &[String]) -> Option<GeocodingResult> {
    if results.is_empty() {
        return None;
    }
    if hints.is_empty() {
        return results.into_iter().next();
    }
    let matched = results.iter().position(|r| {
        let a = r.admin1.as_deref().unwrap_or("").to_lowercase();
        let c = r.country.as_deref().unwrap_or("").to_lowercase();
        hints.iter().any(|h| {
            (!a.is_empty() && (a.contains(h) || h.contains(&a)))
                || (!c.is_empty() && (c.contains(h) || h.contains(&c)))
        })
    });
    let mut results = results;
    Some(results.remove(matched.unwrap_or(0)))
}

pub async fn geocode(
    client: &reqwest::Client,
    location: &str,
) -> Result<GeocodingResult, WeatherError> {
    let (city, hints) = parse_location(location);
    let resp: GeocodingResponse = client
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", city), ("count", "10"), ("language", "en")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    pick_result(resp.results.unwrap_or_default(), &hints)
        .ok_or_else(|| WeatherError::NotFound(location.to_string()))
}

// ---------------------------------------------------------------------------
// WMO weather code → human description
// ---------------------------------------------------------------------------

pub fn wmo_description(code: u8) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 => "Light drizzle",
        53 => "Moderate drizzle",
        55 => "Dense drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Moderate rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Moderate snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Slight rain showers",
        81 => "Moderate rain showers",
        82 => "Violent rain showers",
        85 => "Slight snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => "Unknown",
    }
}

// ---------------------------------------------------------------------------
// Current weather
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct CurrentWeatherResponse {
    current: CurrentBlock,
}

#[derive(Debug, Deserialize)]
struct CurrentBlock {
    time: String,
    temperature_2m: f64,
    relative_humidity_2m: f64,
    apparent_temperature: f64,
    precipitation: f64,
    weather_code: u8,
    wind_speed_10m: f64,
}

#[derive(Debug, Serialize)]
pub struct CurrentWeather {
    pub location: String,
    pub time: String,
    pub temperature: f64,
    pub feels_like: f64,
    pub humidity_pct: f64,
    pub precipitation_mm: f64,
    pub wind_speed_kmh: f64,
    pub condition: String,
    pub temperature_unit: String,
}

pub async fn fetch_current(
    client: &reqwest::Client,
    geo: &GeocodingResult,
    temperature_unit: &str,
) -> Result<CurrentWeather, WeatherError> {
    let resp: CurrentWeatherResponse = client
        .get("https://api.open-meteo.com/v1/forecast")
        .query(&[
            ("latitude", geo.latitude.to_string()),
            ("longitude", geo.longitude.to_string()),
            (
                "current",
                "temperature_2m,relative_humidity_2m,apparent_temperature,precipitation,weather_code,wind_speed_10m".to_string(),
            ),
            ("timezone", "auto".to_string()),
            ("temperature_unit", temperature_unit.to_string()),
            ("forecast_days", "1".to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let c = resp.current;
    Ok(CurrentWeather {
        location: geo.display_name(),
        time: c.time,
        temperature: c.temperature_2m,
        feels_like: c.apparent_temperature,
        humidity_pct: c.relative_humidity_2m,
        precipitation_mm: c.precipitation,
        wind_speed_kmh: c.wind_speed_10m,
        condition: wmo_description(c.weather_code).to_string(),
        temperature_unit: temperature_unit.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Forecast
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ForecastResponse {
    daily: DailyBlock,
}

#[derive(Debug, Deserialize)]
struct DailyBlock {
    time: Vec<String>,
    weather_code: Vec<u8>,
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    precipitation_sum: Vec<f64>,
}

#[derive(Debug, Serialize)]
pub struct DailyForecast {
    pub date: String,
    pub temp_high: f64,
    pub temp_low: f64,
    pub precipitation_mm: f64,
    pub condition: String,
}

#[derive(Debug, Serialize)]
pub struct Forecast {
    pub location: String,
    pub temperature_unit: String,
    pub days: Vec<DailyForecast>,
}

pub async fn fetch_forecast(
    client: &reqwest::Client,
    geo: &GeocodingResult,
    days: u8,
    temperature_unit: &str,
) -> Result<Forecast, WeatherError> {
    let days = days.clamp(1, 16);
    let resp: ForecastResponse = client
        .get("https://api.open-meteo.com/v1/forecast")
        .query(&[
            ("latitude", geo.latitude.to_string()),
            ("longitude", geo.longitude.to_string()),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum".to_string(),
            ),
            ("timezone", "auto".to_string()),
            ("temperature_unit", temperature_unit.to_string()),
            ("forecast_days", days.to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let d = resp.daily;
    let forecast_days = d
        .time
        .iter()
        .enumerate()
        .map(|(i, date)| DailyForecast {
            date: date.clone(),
            temp_high: d.temperature_2m_max.get(i).copied().unwrap_or(0.0),
            temp_low: d.temperature_2m_min.get(i).copied().unwrap_or(0.0),
            precipitation_mm: d.precipitation_sum.get(i).copied().unwrap_or(0.0),
            condition: wmo_description(*d.weather_code.get(i).unwrap_or(&0)).to_string(),
        })
        .collect();

    Ok(Forecast {
        location: geo.display_name(),
        temperature_unit: temperature_unit.to_string(),
        days: forecast_days,
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // --- wmo_description ---

    #[test]
    fn wmo_clear_sky() {
        assert_eq!(wmo_description(0), "Clear sky");
    }

    #[test]
    fn wmo_partly_cloudy() {
        assert_eq!(wmo_description(2), "Partly cloudy");
    }

    #[test]
    fn wmo_fog_both_codes() {
        assert_eq!(wmo_description(45), "Fog");
        assert_eq!(wmo_description(48), "Fog");
    }

    #[test]
    fn wmo_rain_variants() {
        assert_eq!(wmo_description(61), "Light rain");
        assert_eq!(wmo_description(63), "Moderate rain");
        assert_eq!(wmo_description(65), "Heavy rain");
    }

    #[test]
    fn wmo_thunderstorm_with_hail_both_codes() {
        assert_eq!(wmo_description(96), "Thunderstorm with hail");
        assert_eq!(wmo_description(99), "Thunderstorm with hail");
    }

    #[test]
    fn wmo_unknown_code_returns_unknown() {
        assert_eq!(wmo_description(42), "Unknown");
        assert_eq!(wmo_description(100), "Unknown");
    }

    // --- GeocodingResult::display_name ---

    #[test]
    fn display_name_with_admin_and_country() {
        let g = GeocodingResult {
            name: "Portland".into(),
            latitude: 45.5,
            longitude: -122.6,
            country: Some("United States".into()),
            admin1: Some("Oregon".into()),
        };
        assert_eq!(g.display_name(), "Portland, Oregon, United States");
    }

    #[test]
    fn display_name_country_only() {
        let g = GeocodingResult {
            name: "Paris".into(),
            latitude: 48.8,
            longitude: 2.3,
            country: Some("France".into()),
            admin1: None,
        };
        assert_eq!(g.display_name(), "Paris, France");
    }

    #[test]
    fn display_name_name_only() {
        let g = GeocodingResult {
            name: "Somewhere".into(),
            latitude: 0.0,
            longitude: 0.0,
            country: None,
            admin1: None,
        };
        assert_eq!(g.display_name(), "Somewhere");
    }

    // --- Response deserialization ---

    #[test]
    fn deserialize_geocoding_response_with_results() {
        let json = r#"{"results":[{"name":"Seattle","latitude":47.6,"longitude":-122.3,"country":"United States","admin1":"Washington"}]}"#;
        let r: GeocodingResponse = serde_json::from_str(json).unwrap();
        let results = r.results.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Seattle");
        assert!((results[0].latitude - 47.6).abs() < 0.01);
    }

    #[test]
    fn deserialize_geocoding_response_empty_results() {
        let json = r#"{"results":[]}"#;
        let r: GeocodingResponse = serde_json::from_str(json).unwrap();
        assert!(r.results.unwrap().is_empty());
    }

    #[test]
    fn deserialize_geocoding_response_no_results_field() {
        let json = r#"{}"#;
        let r: GeocodingResponse = serde_json::from_str(json).unwrap();
        assert!(r.results.is_none());
    }

    #[test]
    fn deserialize_current_weather_response() {
        let json = r#"{
            "current": {
                "time": "2024-01-15T12:00",
                "temperature_2m": 8.5,
                "relative_humidity_2m": 72.0,
                "apparent_temperature": 5.2,
                "precipitation": 0.0,
                "weather_code": 3,
                "wind_speed_10m": 14.4
            }
        }"#;
        let r: CurrentWeatherResponse = serde_json::from_str(json).unwrap();
        assert!((r.current.temperature_2m - 8.5).abs() < 0.01);
        assert_eq!(r.current.weather_code, 3);
        assert_eq!(r.current.time, "2024-01-15T12:00");
    }

    #[test]
    fn deserialize_forecast_response() {
        let json = r#"{
            "daily": {
                "time": ["2024-01-15", "2024-01-16"],
                "weather_code": [2, 61],
                "temperature_2m_max": [12.0, 8.0],
                "temperature_2m_min": [4.0, 3.0],
                "precipitation_sum": [0.0, 4.2]
            }
        }"#;
        let r: ForecastResponse = serde_json::from_str(json).unwrap();
        assert_eq!(r.daily.time.len(), 2);
        assert_eq!(r.daily.weather_code[1], 61);
        assert!((r.daily.precipitation_sum[1] - 4.2).abs() < 0.01);
    }

    #[test]
    fn days_clamped_to_16() {
        // fetch_forecast clamps; verify clamp logic directly
        assert_eq!(200u8.clamp(1, 16), 16);
        assert_eq!(0u8.clamp(1, 16), 1);
        assert_eq!(7u8.clamp(1, 16), 7);
    }

    // --- parse_location: "City, State" is the format the model actually sends ---

    #[test]
    fn parse_location_city_and_state() {
        let (city, hints) = parse_location("Mesa, Arizona");
        assert_eq!(city, "Mesa");
        assert_eq!(hints, vec!["arizona"]);
    }

    #[test]
    fn parse_location_bare_city() {
        let (city, hints) = parse_location("London");
        assert_eq!(city, "London");
        assert!(hints.is_empty());
    }

    #[test]
    fn parse_location_city_state_country() {
        let (city, hints) = parse_location("Portland, Oregon, United States");
        assert_eq!(city, "Portland");
        assert_eq!(hints, vec!["oregon", "united states"]);
    }

    #[test]
    fn parse_location_trims_whitespace() {
        let (city, hints) = parse_location("  Mesa ,  AZ ");
        assert_eq!(city, "Mesa");
        assert_eq!(hints, vec!["az"]);
    }

    // --- pick_result: disambiguation by admin1/country hint, else population-sorted first ---

    fn geo(name: &str, admin1: Option<&str>, country: Option<&str>) -> GeocodingResult {
        GeocodingResult {
            name: name.into(),
            latitude: 0.0,
            longitude: 0.0,
            admin1: admin1.map(str::to_string),
            country: country.map(str::to_string),
        }
    }

    #[test]
    fn pick_result_matches_state_hint() {
        // "Portland, Oregon" must pick Oregon, not the (population-first) Maine Portland.
        let results = vec![
            geo("Portland", Some("Maine"), Some("United States")),
            geo("Portland", Some("Oregon"), Some("United States")),
        ];
        let picked = pick_result(results, &["oregon".to_string()]).unwrap();
        assert_eq!(picked.admin1.as_deref(), Some("Oregon"));
    }

    #[test]
    fn pick_result_falls_back_to_first_when_hint_unmatched() {
        // "Mesa, AZ" — the abbreviation won't match admin1 "Arizona", so take the top (largest) Mesa.
        let results = vec![
            geo("Mesa", Some("Arizona"), Some("United States")),
            geo("Mesa", Some("Washington"), Some("United States")),
        ];
        let picked = pick_result(results, &["az".to_string()]).unwrap();
        assert_eq!(picked.admin1.as_deref(), Some("Arizona"));
    }

    #[test]
    fn pick_result_no_hints_takes_first() {
        let results = vec![
            geo("London", Some("England"), Some("United Kingdom")),
            geo("London", Some("Ontario"), Some("Canada")),
        ];
        let picked = pick_result(results, &[]).unwrap();
        assert_eq!(picked.country.as_deref(), Some("United Kingdom"));
    }

    #[test]
    fn pick_result_empty_is_none() {
        assert!(pick_result(vec![], &["arizona".to_string()]).is_none());
    }
}
