use std::sync::Arc;

use turbomcp::prelude::*;

use crate::weather;

#[derive(Clone)]
pub struct WeatherServer {
    client: Arc<reqwest::Client>,
}

#[turbomcp::server(name = "liberado-weather-mcp", version = "0.1.0")]
impl WeatherServer {
    pub fn new() -> Self {
        Self {
            client: Arc::new(
                reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(10))
                    .build()
                    .expect("failed to build HTTP client"),
            ),
        }
    }

    #[tool("Get current weather conditions for a location. Accepts city names, addresses, or landmarks (e.g. 'Portland, Oregon', 'London', 'Tokyo'). temperature_unit: 'celsius' (default) or 'fahrenheit'.")]
    async fn get_current_weather(
        &self,
        location: String,
        temperature_unit: Option<String>,
    ) -> McpResult<String> {
        let unit = temperature_unit
            .as_deref()
            .unwrap_or("celsius")
            .to_lowercase();
        let unit = if unit == "fahrenheit" { "fahrenheit" } else { "celsius" };

        let geo = weather::geocode(&self.client, &location)
            .await
            .map_err(|e| McpError::internal(e.to_string()))?;

        let current = weather::fetch_current(&self.client, &geo, unit)
            .await
            .map_err(|e| McpError::internal(e.to_string()))?;

        serde_json::to_string_pretty(&current).map_err(|e| McpError::internal(e.to_string()))
    }

    #[tool("Get a multi-day weather forecast for a location. days: 1–16, default 7. temperature_unit: 'celsius' (default) or 'fahrenheit'.")]
    async fn get_forecast(
        &self,
        location: String,
        days: Option<u8>,
        temperature_unit: Option<String>,
    ) -> McpResult<String> {
        let unit = temperature_unit
            .as_deref()
            .unwrap_or("celsius")
            .to_lowercase();
        let unit = if unit == "fahrenheit" { "fahrenheit" } else { "celsius" };
        let days = days.unwrap_or(7);

        let geo = weather::geocode(&self.client, &location)
            .await
            .map_err(|e| McpError::internal(e.to_string()))?;

        let forecast = weather::fetch_forecast(&self.client, &geo, days, unit)
            .await
            .map_err(|e| McpError::internal(e.to_string()))?;

        serde_json::to_string_pretty(&forecast).map_err(|e| McpError::internal(e.to_string()))
    }
}
