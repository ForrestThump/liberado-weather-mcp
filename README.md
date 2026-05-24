# liberado-weather-mcp

A [Model Context Protocol](https://modelcontextprotocol.io/) server that provides weather tools to AI assistants. Built in Rust using [TurboMCP](https://crates.io/crates/turbomcp). Consumes the free [Open-Meteo](https://open-meteo.com/) API — no API key required.

## Tools

| Tool | Description |
|---|---|
| `get_current_weather` | Current conditions for any location (temperature, feels-like, humidity, precipitation, wind, WMO condition) |
| `get_forecast` | Daily high/low, precipitation, and condition for 1–16 days |

Both tools accept a free-text `location` (city name, address, or landmark) and an optional `temperature_unit` (`"celsius"` or `"fahrenheit"`, default celsius).

`get_forecast` also accepts `days` (1–16, default 7).

## Running

### Docker (production)

Deployed on the AI node via `docker-compose.ai.yml`. Port is configured by `LIBERADO_WEATHER_MCP_HOST_PORT` in the homelab `.env` (default maps to 8018 on the host, 8000 in the container).

```bash
# from homelab root
./scripts/run_profile.sh core_ai
```

### Local development

```bash
cargo run
# or with a custom bind address
BIND_ADDR=127.0.0.1:9000 cargo run
```

The server listens on `0.0.0.0:8000` by default (`BIND_ADDR` env var overrides).

### Tests

```bash
cargo test --lib
```

## MCP endpoint

```
http://<host>:8018/
```

Registered in OpenClaw and LibreChat as `liberado-weather-mcp`.

## External APIs

All requests go to Open-Meteo — no authentication, no rate-limit keys.

| Endpoint | Purpose |
|---|---|
| `https://geocoding-api.open-meteo.com/v1/search` | Resolve location name → lat/lon |
| `https://api.open-meteo.com/v1/forecast` | Current conditions and daily forecast |
