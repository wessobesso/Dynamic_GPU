# NVPCF investigation artifacts

| File | Provenance |
| --- | --- |
| `ssdt21.dsl` | Local-only host ACPI dump. Excluded from the public repository. |
| `SSDT_NPCF.dsl` / `.aml` | Approximate guest SSDT already injected into `dynamicgpu-win11` |
| `SSDT1_battery.dsl` | Guest battery SSDT that resolved Code 43; do not modify lightly |
| `nvpcf.sys` / `nvpcf.inf` | Extracted from NVIDIA notebook driver package **621.47** (`32.0.16.2067`), matching the guest NVPCF package lineage |

These are evidence copies for DynamicGPU documentation and reverse engineering. They are not automatically deployed by the build.

Public clones will not contain `ssdt21.dsl`, `nvpcf.sys`, or `nvpcf.inf`. Recreate the host ACPI dump locally if reverse-engineering work needs the original OEM table. The guest tables in this directory are the publishable SSDT sources.
