# Architecture — liberado-weather-mcp

## Overview

A stateless HTTP MCP server. Each tool call triggers two sequential Open-Meteo API requests (geocoding, then weather) and returns a JSON string to the caller. No database, no cache, no secrets.

## Source layout

```
src/
  main.rs      — entry point: reads BIND_ADDR, starts TurboMCP HTTP server
  lib.rs       — re-exports server and weather modules (for integration tests)
  server.rs    — MCP tool definitions via #[turbomcp::server] macro
  weather.rs   — Open-Meteo API client, types, WMO code table, unit tests
```

## Request flow

```
MCP client
    │
    │  HTTP POST /   (MCP JSON-RPC)
    ▼
TurboMCP runtime  (turbomcp::Transport::http)
    │
    ▼
WeatherServer::get_current_weather / get_forecast
    │
    ├─► geocode(location)
    │       GET geocoding-api.open-meteo.com/v1/search
    │       Returns: GeocodingResult { name, latitude, longitude, country, admin1 }
    │
    └─► fetch_current / fetch_forecast
            GET api.open-meteo.com/v1/forecast
            Returns: CurrentWeather / Forecast  (serialized to JSON string)
```

## Key types

| Type | Module | Role |
|---|---|---|
| `WeatherServer` | `server` | TurboMCP server struct; holds a shared `reqwest::Client` |
| `GeocodingResult` | `weather` | Lat/lon + display name from geocoding response |
| `CurrentWeather` | `weather` | Flattened current-conditions payload returned to the model |
| `Forecast` | `weather` | Wrapper around `Vec<DailyForecast>` |
| `DailyForecast` | `weather` | Per-day high/low/precipitation/condition |
| `WeatherError` | `weather` | `thiserror` enum: Http, NotFound, Api |

## Design decisions

**Single shared `reqwest::Client`** — connection pooling across tool calls without any explicit state beyond the client handle. `WeatherServer` is `Clone` because TurboMCP requires it; the `Arc<Client>` makes cloning cheap.

**Two-step geocoding** — Open-Meteo's forecast endpoint requires lat/lon, not a place name. Geocoding is a separate request rather than a hardcoded coordinate map, so the tools accept natural-language location strings.

**WMO codes decoded server-side** — the model receives a human-readable condition string (`"Light rain"`) rather than a numeric WMO code, avoiding the need for the model to know the WMO table.

**No caching** — Open-Meteo is free and fast. Adding a TTL cache would complicate the service for negligible gain at homelab call volumes.

**`temperature_unit` passed through to Open-Meteo** — the API handles the conversion natively, so no unit math lives in this service.

## Dependencies

| Crate | Purpose |
|---|---|
| `turbomcp` | MCP server framework (HTTP transport, tool macro) |
| `tokio` | Async runtime |
| `reqwest` | HTTP client for Open-Meteo calls |
| `serde` / `serde_json` | JSON serialization |
| `thiserror` | Typed error enum |
| `tracing` / `tracing-subscriber` | Structured logging |
| `wiremock` (dev) | HTTP mock server for integration tests |

## Deployment

- **Image**: multi-stage Dockerfile — `rust:1.89-slim-bookworm` builder → `debian:bookworm-slim` runtime (~15 MiB RSS).
- **Resources**: capped at 64 MiB RAM, 0.2 CPU in the AI-node compose profile.
- **Health check**: `curl http://localhost:8000/` every 30 s.
- **Port**: container 8000 → host `LIBERADO_WEATHER_MCP_HOST_PORT` (8018 in production).
- **No volumes, no secrets** — fully stateless; Open-Meteo requires no credentials.
