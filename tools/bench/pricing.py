"""Price table lookup. A missing price gives None, never an invented number."""

import json
from pathlib import Path


def load_prices(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))["prices"]


def cost_usd(prices, backend, model, usage):
    """Cost of one trial in USD from token usage, or None when unknown.

    Subscription entries have no per-token price unless an API-equivalent price
    was filled in by hand (see README.md, "Costs").
    """
    p = prices.get(f"{backend}/{model}")
    if not p or p.get("input_per_m") is None or p.get("output_per_m") is None:
        return None
    inp, out = usage.get("input_tokens"), usage.get("output_tokens")
    if inp is None or out is None:
        return None
    cache = usage.get("cache_read_tokens") or 0
    cache_price = p.get("cache_read_per_m")
    if cache and cache_price is None:
        return None  # cached tokens used but their price is not known
    return (inp * p["input_per_m"] + out * p["output_per_m"] + cache * (cache_price or 0)) / 1_000_000
