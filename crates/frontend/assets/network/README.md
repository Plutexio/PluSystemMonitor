# Data of the Network page

Made by `generate.py`; run it again now and then, as addresses change hands.

| File | What | From | Licence |
|---|---|---|---|
| `world.json` | Country outlines, already projected | [Natural Earth](https://www.naturalearthdata.com) 1:50m | Public domain |
| `ranges.bin.z` | Country per address range | [geo-whois-asn-country](https://github.com/sapics/ip-location-db/tree/main/geo-whois-asn-country) | CC0 |
| | Network (AS) per address range | [IPtoASN](https://iptoasn.com), by way of [ip-location-db](https://github.com/sapics/ip-location-db/tree/main/iptoasn-asn) | PDDL |

`ranges.bin.z` is zlib around these sections, each a little-endian `u32` length
and that many bytes (a varint is LEB128):

1. Country codes, two letters each
2. AS numbers, varints
3. AS names, one per line, in the order of 2
4. For IPv4, where each range starts: varints, each the distance from the one before
5. For IPv4, each range's country: a byte, 1-based into 1; 0 is none
6. For IPv4, each range's network: varints, 1-based into 2; 0 is none
7. to 9. The same for IPv6, by the first 64 bits of the address

Cities come from [DB-IP's](https://db-ip.com/db/download/ip-to-city-lite) free
database (CC BY 4.0), which is too big to include: the app downloads it when asked.
