#!/usr/bin/env python3
"""One page per event after `trunk build`: a real title, description, flyer and share-card tags, so
search engines can index a single night and a link shared to WhatsApp or Instagram shows it, not the
site's generic card. The page also opens the app itself (`#event=…`). Writes sitemap.xml and robots.txt.
"""
import hashlib
import html
import json
import pathlib
import re
import unicodedata
import urllib.parse

SITE = "https://dakagoa.github.io/G-RaveON"
ROOT = pathlib.Path(__file__).resolve().parent.parent
DIST = ROOT / "ui" / "dist"
ICON = f"{SITE}/pwa/512x512.png"

STYLE = """
:root{color-scheme:dark}*{box-sizing:border-box}
body{margin:0;background:#000;color:#f4f2ff;font:16px/1.5 'Instrument Sans',system-ui,sans-serif}
a{color:#8f7bff}
.wrap{max-width:44rem;margin:0 auto;padding:24px 18px 60px}
.top{display:flex;justify-content:space-between;align-items:center;padding:14px 0}
.logo{font:800 1.2rem/1 'Unbounded',sans-serif;letter-spacing:-.03em;background:linear-gradient(90deg,#a855f7,#ff3ec8,#00e5ff);-webkit-background-clip:text;background-clip:text;color:transparent;text-decoration:none}
h1{font:800 clamp(1.7rem,6vw,2.6rem)/1.1 'Unbounded',sans-serif;margin:8px 0 10px;letter-spacing:-.02em}
.when{color:#c9b8ff;font-weight:600}
.flyer{width:100%;height:auto;border-radius:16px;margin:16px 0;border:1px solid #26203a}
.meta{display:grid;gap:6px;margin:10px 0 18px;color:#cfc8e8}
.meta b{color:#fff;font-weight:600}
.tag{display:inline-block;padding:3px 10px;border:1px solid #332a4d;border-radius:999px;color:#c9b8ff;font-size:.82rem;margin:0 6px 6px 0}
.info{white-space:pre-line;color:#d8d2ee}
.button{display:inline-block;margin-top:18px;padding:11px 18px;border-radius:999px;background:linear-gradient(90deg,#7c3aed,#ff3ec8);color:#fff;font-weight:700;text-decoration:none}
.cancel{margin:14px 0;padding:10px 14px;border:1px solid #ff3e6c;border-radius:12px;color:#ff9db3}
.foot{margin-top:30px;color:#8b83a6;font-size:.85rem}
"""


def clean(value):
    """Plain text: NFKC, no control characters, collapsed spaces."""
    text = unicodedata.normalize("NFKC", str(value or ""))
    text = "".join(c for c in text if c.isprintable() or c in "\n\t")
    return re.sub(r"[ \t]+", " ", text).strip()


def slugify(text):
    text = unicodedata.normalize("NFKD", clean(text)).encode("ascii", "ignore").decode()
    text = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return text[:48].strip("-")


def slug(event):
    # The id hash keeps the address stable when an organiser renames the event.
    tag = hashlib.sha1(event.get("id", "").encode()).hexdigest()[:6]
    parts = [slugify(event.get("title", "")), slugify(event.get("city", "")), clean(event.get("start", ""))[:10], tag]
    return "-".join(p for p in parts if p)


def display_start(event):
    """'Fri 5 Dec 2026, 23:00' from the venue's wall-clock start."""
    start = clean(event.get("start", ""))
    days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    if len(start) < 16:
        return start.replace("T", " ")
    import datetime

    try:
        day = datetime.date.fromisoformat(start[:10])
        when = f"{days[day.weekday()]} {day.day} {months[day.month - 1]} {day.year}"
    except ValueError:
        return start.replace("T", " ")
    if event.get("end"):
        return f"{when}, {start[11:16]} until {clean(event['end']).replace('T', ' ')[11:16] or 'late'}"
    return f"{when}, {start[11:16]}"


def place(event):
    bits = [clean(event.get("venue", "")), clean(event.get("city", "")), clean(event.get("country", ""))]
    return ", ".join(b for b in bits if b)


def description(event):
    bits = [clean(event.get("title", "")), display_start(event), place(event)]
    genres = [clean(g) for g in event.get("genres", []) if clean(g)]
    if genres:
        bits.append(", ".join(genres))
    line = " · ".join(b for b in bits if b)
    info = clean(event.get("info", ""))
    if info:
        line += f". {info}"
    return line[:300]


def esc(value):
    return html.escape(clean(value), quote=True)


def page(event, url):
    name = clean(event.get("title", "")) or "Event"
    when = display_start(event)
    where = place(event)
    flyer = clean(event.get("image", ""))
    flyer = flyer if flyer.startswith("http") else ""
    share = flyer or ICON
    genres = "".join(f'<span class="tag">{esc(g)}</span>' for g in event.get("genres", []) if clean(g))
    cancelled = bool(event.get("cancelled"))
    app = f"{SITE}/#event={urllib.parse.quote(event.get('id', ''), safe='')}"
    venue_key = f"{clean(event.get('venue', ''))}|{clean(event.get('city', ''))}"
    venue = f"{SITE}/#venue={urllib.parse.quote(venue_key, safe='')}"
    venue_link = f'<a href="{venue}">More at this venue</a>' if clean(event.get("venue", "")) else ""
    lineup = clean(event.get("lineup", ""))
    fee = clean(event.get("fee", ""))
    info = clean(event.get("info", ""))
    tickets = clean(event.get("url", ""))
    ticket_link = f'<p><a class="button" href="{esc(tickets)}" rel="noopener">Tickets and details</a></p>' if tickets.startswith("http") else ""
    kind = "Festival" if event.get("kind") == "Festival" else "Party"
    start_utc = clean(event.get("start_utc", ""))
    end_utc = clean(event.get("end", ""))
    country_code = clean(event.get("country_code", "")) or "ZZ"
    lat = event.get("lat")
    lon = event.get("lon")
    geo = f',"geo":{{"@type":"GeoCoordinates","latitude":{lat},"longitude":{lon}}}' if isinstance(lat, (int, float)) and isinstance(lon, (int, float)) else ""
    end_ld = f',"endDate":"{esc(end_utc)}"' if end_utc else ""
    offers = f',"offers":{{"@type":"Offer","url":"{esc(tickets)}"}}' if tickets.startswith("http") else ""
    ld = (
        '{"@context":"https://schema.org","@type":"Event"'
        f',"name":"{esc(name)}"'
        f',"startDate":"{esc(start_utc)}"'
        f"{end_ld}"
        f',"eventStatus":"{"https://schema.org/EventCancelled" if cancelled else "https://schema.org/EventScheduled"}"'
        f',"eventAttendanceMode":"https://schema.org/OfflineEventAttendanceMode"'
        f',"image":["{esc(share)}"]'
        f',"description":"{esc(description(event))}"'
        f',"location":{{"@type":"Place","name":"{esc(clean(event.get("venue", "")) or where)}","address":{{"@type":"PostalAddress","addressLocality":"{esc(event.get("city", ""))}","addressCountry":"{esc(country_code)}"}}}}{geo}'
        f"{offers}"
        "}"
    )
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{esc(name)} — {esc(when)}{(" · " + esc(where)) if where else ""} | G-RaveON</title>
<meta name="description" content="{esc(description(event))}" />
<link rel="canonical" href="{url}" />
<meta property="og:type" content="article" />
<meta property="og:site_name" content="G-RaveON" />
<meta property="og:title" content="{esc(name)}" />
<meta property="og:description" content="{esc(description(event))}" />
<meta property="og:url" content="{url}" />
<meta property="og:image" content="{esc(share)}" />
<meta name="twitter:card" content="summary_large_image" />
<meta name="twitter:title" content="{esc(name)}" />
<meta name="twitter:description" content="{esc(description(event))}" />
<meta name="twitter:image" content="{esc(share)}" />
<meta name="theme-color" content="#000000" />
<link rel="icon" href="{SITE}/pwa/512x512.png" type="image/png" />
<script type="application/ld+json">{ld}</script>
<style>{STYLE}</style>
</head>
<body>
<div class="wrap">
<div class="top"><a class="logo" href="{SITE}/">G-RaveON</a><a href="{app}">Open the app</a></div>
<p class="when">{esc(when)} · {kind}</p>
<h1>{esc(name)}</h1>
{f'<p class="cancel">This event was cancelled. Check with the organiser before you travel.</p>' if cancelled else ''}
{where and f'<p class="meta"><b>{esc(where)}</b></p>' or ''}
{flyer and f'<img class="flyer" src="{esc(flyer)}" alt="{esc(name)} flyer" />' or ''}
<div>{genres}</div>
<div class="meta">
{lineup and f'<p><b>Line-up:</b> {esc(lineup)}</p>' or ''}
{fee and f'<p><b>Entry:</b> {esc(fee)}</p>' or ''}
</div>
{info and f'<p class="info">{esc(info)}</p>' or ''}
{ticket_link}
<p><a class="button" href="{app}">Open in G-RaveON</a></p>
<p class="foot">{venue_link} · <a href="{SITE}/">All parties and festivals</a> · times are shown at the venue.</p>
</div>
</body>
</html>
"""


def main():
    feed_path = DIST / "events.json"
    if not feed_path.exists():
        print(f"no {feed_path}, skipping event pages")
        return
    feed = json.loads(feed_path.read_text(encoding="utf-8"))
    pages = DIST / "e"
    pages.mkdir(parents=True, exist_ok=True)
    urls = [f"{SITE}/"]
    written = 0
    for event in feed.get("events", []):
        if not event.get("id"):
            continue
        path = pages / slug(event) / "index.html"
        url = f"{SITE}/e/{path.parent.name}/"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(page(event, url), encoding="utf-8")
        urls.append(url)
        written += 1
    sitemap = "".join(f"<url><loc>{html.escape(u)}</loc></url>" for u in urls)
    (DIST / "sitemap.xml").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'
        + sitemap
        + "</urlset>\n",
        encoding="utf-8",
    )
    (DIST / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {SITE}/sitemap.xml\n", encoding="utf-8")
    print(f"{written} event pages and sitemap.xml -> {DIST}")


if __name__ == "__main__":
    main()
