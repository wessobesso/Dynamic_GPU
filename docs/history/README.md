# History

These documents record how DynamicGPU was researched and built on the reference laptop (Intel + NVIDIA RTX 5060). They are kept as a record and are not maintained. Commands, paths and conclusions in them may be out of date. Where they disagree with the current documentation, the current documentation wins: start with the [README](../../README.md) and [ARCHITECTURE](../ARCHITECTURE.md).

| Document | Content |
| --- | --- |
| [PHASE1](PHASE1.md), [PHASE2](PHASE2.md), [PHASE2A](PHASE2A.md) | Early discovery and reset diagnostics |
| [LINUX_INTERFACES](LINUX_INTERFACES.md) | sysfs and tools used by the early phases |
| [UNKNOWN](UNKNOWN.md) | Open questions of the early phases, some since resolved |
| [NVIDIA_RUNTIME_RESTORATION](NVIDIA_RUNTIME_RESTORATION.md) | Research on returning the NVIDIA GPU to Linux |
| [BOOT_TIME_GPU_ARCHITECTURE](BOOT_TIME_GPU_ARCHITECTURE.md), [EARLY_BOOT_ARCHITECTURE](EARLY_BOOT_ARCHITECTURE.md) | Boot-time isolation designs |
| [PHASE4_REVISED_ARCHITECTURE](PHASE4_REVISED_ARCHITECTURE.md), [PHASE4A](PHASE4A_BOOT_IMPLEMENTATION_PLAN.md), [PHASE4C](PHASE4C_DETERMINISTIC_BOOT_DESIGN.md) | Reboot-based mode selection, before runtime switching was verified |
| [reports/](reports/) | Investigation and test reports from phases 1 to 4 and the NVPCF work |

The boot-isolation runbook, [PHASE4D_IMPLEMENTATION_RUNBOOK](../PHASE4D_IMPLEMENTATION_RUNBOOK.md), stays in `docs/` because it describes files installed on the reference laptop and how to remove them.

Some reports name files that are not published: firmware dumps, screenshots, logs and a temporary EDK2 checkout from the reference laptop. Such names are marked "historical reference".
