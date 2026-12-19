# Project: Aero Ruby — EffectCraft Wasm Plug-in Suite

## Identity & Naming Conventions
- **Vendor / Author:** `Aero`
- **Suite Name:** `Aero Ruby`
- **Effect Category:** `Ruby`
- **Effect Display Names:** `R_<EffectName>` in PascalCase (e.g., `R_WarpChroma`, `R_Flicker`, `R_Rays`).
- **Crate & Binary Names:** `r-<kebab-name>` for Cargo crates, outputting `r_<snake_name>.wasm` binaries.
- **Explicit Exclusions:** Do NOT implement Shake, Glow, or Motion Blur (`BlurMoCurves`)—those are already covered by existing plug-ins.
