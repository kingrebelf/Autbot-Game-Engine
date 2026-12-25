# Photo scans

Tileable photographs of real surfaces with their relief, from [ambientCG](https://ambientcg.com) and
[Poly Haven](https://polyhaven.com), all published under CC0 1.0 (public domain dedication: free to use, change and ship
without credit). `SOURCES.json` lists every scan with its page, licence and real size.

They are built into the executable. `src/scans.rs` reads them (`scans::load(area, name, side)`); the file format is
described at its top.

To add one:

1. Check that its page says CC0 and add an entry to `SOURCES.json` under the area that uses it (`ground`, `plants`...).
2. Run `python3 tools/scans/pack.py <area> <name>` (needs numpy and Pillow). It downloads the 2K maps into a cache
   outside the repository and writes the small pictures here, some 2 MB per scan.

Only CC0 scans may go in: a test checks the list.
