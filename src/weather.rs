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

pub async fn geocode(
    client: &reqwest::Client,
    location: &str,
) -> Result<GeocodingResult, WeatherError> {
    let resp: GeocodingResponse = client
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query(&[("name", location), ("count", "1"), ("language", "en")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    resp.results
        .and_then(|mut r| if r.is_empty() { None } else { Some(r.remove(0)) })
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
}
