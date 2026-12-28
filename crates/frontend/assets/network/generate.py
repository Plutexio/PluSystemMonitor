#!/usr/bin/env python3
"""Makes the Network page's data: world.json (the map) and ranges.bin.z (which
country and which network an IP address belongs to). See README.md.

    ./generate.py [DOWNLOAD_DIR]

Needs only Python and an internet connection. Downloads are kept in
DOWNLOAD_DIR (default: a temporary folder) and used again if there already.
"""

import csv
import ipaddress
import json
import math
import pathlib
import struct
import sys
import tempfile
import urllib.request
import zlib
from collections import Counter

HERE = pathlib.Path(__file__).parent
IP = "https://cdn.jsdelivr.net/npm/@ip-location-db"
SOURCES = {
    "countries.geojson": "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/"
    "v5.1.2/geojson/ne_50m_admin_0_countries.geojson",
    "country4.csv": f"{IP}/geo-whois-asn-country/geo-whois-asn-country-ipv4-num.csv",
    "country6.csv": f"{IP}/geo-whois-asn-country/geo-whois-asn-country-ipv6.csv",
    "asn4.csv": f"{IP}/iptoasn-asn/iptoasn-asn-ipv4-num.csv",
    "asn6.csv": f"{IP}/iptoasn-asn/iptoasn-asn-ipv6.csv",
}

# Networks people meet every day, by the names they know them by.
NAMES = {
    13335: "Cloudflare", 15169: "Google", 396982: "Google Cloud", 16509: "Amazon",
    14618: "Amazon", 8075: "Microsoft", 8068: "Microsoft", 32934: "Meta", 54113: "Fastly",
    20940: "Akamai", 16625: "Akamai", 63949: "Akamai (Linode)", 2906: "Netflix",
    32590: "Valve", 24940: "Hetzner", 16276: "OVHcloud", 36459: "GitHub", 714: "Apple",
    6185: "Apple", 13414: "X", 399358: "Anthropic", 14061: "DigitalOcean", 20473: "Vultr",
    46489: "Twitch", 57976: "Blizzard", 6507: "Riot Games", 22697: "Roblox",
    62041: "Telegram", 59930: "Telegram", 62014: "Telegram", 19679: "Dropbox",
    14907: "Wikimedia", 45102: "Alibaba Cloud", 5617: "Orange Polska",
    12912: "T-Mobile Polska", 3356: "Lumen", 1299: "Arelion", 174: "Cogent",
    6939: "Hurricane Electric",
}

# --- The map -----------------------------------------------------------------

WIDTH = 1000.0
# What is shown: the north of Greenland down to Cape Horn. No Antarctica.
NORTH, SOUTH = 84.0, -57.0
# Detail left out, in the map's units: about half a pixel at four times zoom.
TOLERANCE = 0.15
SMALLEST_AREA = 0.03


def natural_earth(longitude, latitude):
    """The Natural Earth projection; geo.rs has the same one."""
    p, l = math.radians(latitude), math.radians(longitude)
    p2 = p * p
    p4 = p2 * p2
    x = l * (0.8707 - 0.131979 * p2 + p4 * (-0.013791 + p4 * (0.003971 * p2 - 0.001529 * p4)))
    y = p * (1.007226 + p2 * (0.015085 + p4 * (-0.044475 + 0.028874 * p2 - 0.005916 * p4)))
    return x, y


HALF = natural_earth(180, 0)[0]
SCALE = WIDTH / (2 * HALF)
TOP = natural_earth(0, NORTH)[1]
HEIGHT = (TOP - natural_earth(0, SOUTH)[1]) * SCALE


def project(longitude, latitude):
    x, y = natural_earth(longitude, latitude)
    return (x + HALF) * SCALE, (TOP - y) * SCALE


def simplify(points, tolerance):
    """Douglas-Peucker, without recursion."""
    keep = [False] * len(points)
    keep[0] = keep[-1] = True
    stack = [(0, len(points) - 1)]
    while stack:
        a, b = stack.pop()
        (ax, ay), (bx, by) = points[a], points[b]
        dx, dy = bx - ax, by - ay
        length = math.hypot(dx, dy)
        far, at = tolerance, None
        for i in range(a + 1, b):
            px, py = points[i]
            if length:
                t = max(0, min(1, ((px - ax) * dx + (py - ay) * dy) / length ** 2))
                d = math.hypot(px - ax - t * dx, py - ay - t * dy)
            else:
                d = math.hypot(px - ax, py - ay)
            if d > far:
                far, at = d, i
        if at is not None:
            keep[at] = True
            stack += [(a, at), (at, b)]
    return [p for p, k in zip(points, keep) if k]


def area(ring):
    return abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(ring, ring[1:] + ring[:1]))) / 2


def world(source):
    countries = {}
    for feature in json.loads(source.read_text())["features"]:
        properties, geometry = feature["properties"], feature["geometry"]
        if properties["NAME"] == "Antarctica":
            continue
        code = properties["ISO_A2_EH"]
        x, y = project(properties["LABEL_X"], properties["LABEL_Y"])
        polygons = geometry["coordinates"]
        if geometry["type"] == "Polygon":
            polygons = [polygons]
        path = []
        for polygon in polygons:
            for ring in polygon:
                # A ring ends where it starts; that point splits it in two for simplify.
                points = [project(*point) for point in ring]
                middle = len(points) // 2
                points = (simplify(points[: middle + 1], TOLERANCE)[:-1]
                          + simplify(points[middle:], TOLERANCE)[:-1])
                if len(points) >= 3 and area(points) >= SMALLEST_AREA:
                    path.append("M" + "L".join(f"{a:.2f} {b:.2f}" for a, b in points) + "Z")
        # Disputed areas without a code of their own ("-99") are still land.
        entry = countries.setdefault(code, {"code": "" if code == "-99" else code, "path": ""})
        entry["path"] += "".join(path)
        # A country's own entry names it, not that of a dependency under the same code.
        if "name" not in entry or properties["TYPE"] in ("Sovereign country", "Country"):
            entry.update(
                name=properties["NAME_LONG"], x=round(x, 1), y=round(y, 1),
                latitude=round(properties["LABEL_Y"], 2),
                longitude=round(properties["LABEL_X"], 2),
            )
    return {
        "width": WIDTH,
        "height": round(HEIGHT, 2),
        "countries": sorted(countries.values(), key=lambda c: c["code"]),
    }


# --- Addresses ---------------------------------------------------------------


def read_ranges(path, v6):
    """(first, last, rest of the row). IPv6 is cut to its first 64 bits:
    nothing smaller than that is routed on its own."""
    with open(path, encoding="utf-8", newline="") as file:
        for first, last, *rest in csv.reader(file):
            if v6:
                first = int(ipaddress.ip_address(first)) >> 64
                last = int(ipaddress.ip_address(last)) >> 64
            yield int(first), int(last), rest


def steps(ranges):
    """Where the value changes, gaps included."""
    out, end = [], 0
    for first, last, value in sorted(ranges, key=lambda r: r[0]):
        if first > end:
            out.append((end, None))
        out.append((first, value))
        end = max(end, last + 1)
    out.append((end, None))
    return out


def merge(a, b):
    """Two lists of steps into one of (start, value of a, value of b)."""
    out, i, j, va, vb = [], 0, 0, None, None
    while i < len(a) or j < len(b):
        at = min(a[i][0] if i < len(a) else math.inf, b[j][0] if j < len(b) else math.inf)
        while i < len(a) and a[i][0] == at:
            va, i = a[i][1], i + 1
        while j < len(b) and b[j][0] == at:
            vb, j = b[j][1], j + 1
        if not out or out[-1][1:] != (va, vb):
            out.append((at, va, vb))
    return out


def varint(number):
    out = bytearray()
    while number > 127:
        out.append(number & 127 | 128)
        number >>= 7
    out.append(number)
    return out


def tidy(asn, name):
    """"GTELECOM-AS-AP Gtelecom Pty Ltd" → "Gtelecom Pty Ltd"."""
    if asn in NAMES:
        return NAMES[asn]
    handle, _, rest = name.partition(" ")
    if rest and handle == handle.upper():
        name = rest.removeprefix("- ")
    return " ".join(name.split())[:60]


def pack(downloads):
    merged, names = {}, {}
    for version in (4, 6):
        countries = [(a, b, row[0]) for a, b, row
                     in read_ranges(downloads / f"country{version}.csv", version == 6)]
        networks = []
        for a, b, (asn, name) in read_ranges(downloads / f"asn{version}.csv", version == 6):
            asn = int(asn)
            # 0 is "not routed".
            if asn:
                names[asn] = tidy(asn, name)
                networks.append((a, b, asn))
        merged[version] = merge(steps(countries), steps(networks))

    rows = [row for table in merged.values() for row in table]
    # The most common come first, so their numbers are short.
    asns = [asn for asn, _ in Counter(r[2] for r in rows if r[2]).most_common()]
    codes = sorted({r[1] for r in rows if r[1]})
    asn_index = {asn: i + 1 for i, asn in enumerate(asns)}
    code_index = {code: i + 1 for i, code in enumerate(codes)}

    sections = [
        "".join(codes).encode(),
        b"".join(varint(asn) for asn in asns),
        "\n".join(names[asn] for asn in asns).encode(),
    ]
    for table in merged.values():
        starts, countries, networks, before = bytearray(), bytearray(), bytearray(), 0
        for start, code, asn in table:
            starts += varint(start - before)
            before = start
            countries.append(code_index.get(code, 0))
            networks += varint(asn_index.get(asn, 0))
        sections += [bytes(starts), bytes(countries), bytes(networks)]
    data = b"".join(struct.pack("<I", len(s)) + s for s in sections)
    return zlib.compress(data, 9), len(rows), len(asns)


def main():
    downloads = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp())
    downloads.mkdir(parents=True, exist_ok=True)
    for name, url in SOURCES.items():
        if not (downloads / name).exists():
            print("downloading", url)
            urllib.request.urlretrieve(url, downloads / name)

    text = json.dumps(world(downloads / "countries.geojson"), ensure_ascii=False,
                      separators=(",", ":"))
    (HERE / "world.json").write_text(text, encoding="utf-8")
    print(f"world.json: {len(text) // 1024} KiB, {text.count('L')} points")

    data, rows, networks = pack(downloads)
    (HERE / "ranges.bin.z").write_bytes(data)
    print(f"ranges.bin.z: {len(data) // 1024} KiB, {rows} ranges, {networks} networks")


if __name__ == "__main__":
    main()
