Most of these files are invented test data for dhruva-tides. The stations, places and numbers are made up and are not copied from any real data set.

golden_gate_2021 and golden_gate_2021.IDX are NOT invented. They are real
NOAA harmonic constants (public domain) for Golden Gate Bridge 0.88 nmi NE,
bin 17 (21 ft), station SFB1202_17, as distributed in XTide's
harmonics-dwf-20210110-free.tcd (2021-01-10). Made once with
  cargo run -p dhruva-tides --example tcd_to_idx -- \
    harmonics-dwf-20210110-free.tcd SFB1202_17 2026 2028 \
    tests/fixtures/idx/golden_gate_2021
Only the non-zero constituents and the years 2026 to 2028 are kept. The
station's meridian is -08:00 (the 2025 file has 0), which is why it is used
to test the meridian sign.
