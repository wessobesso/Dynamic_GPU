# NVPCF `_DSM` Function 2 Trigger Analysis

**Artifact:** `artifacts/nvpcf/nvpcf.sys`  
**ImageBase:** `0x140000000`  
**DsmEval / ACPI evaluate helper:** `0x1400014C0`  
**Date:** 2026-12-17  

## Executive verdict

`nvpcf.sys` evaluates ACPI `_DSM` **function 2** from several **callback / vtable** sites. The dominant runtime mechanism is **event-driven**: a system worker thread waits on a `KeWaitForSingleObject` event, and separate notification/work callbacks invoke slots at object offsets `+0x1c8` / `+0x1d0`.

**No evidence was found of a periodic timer loop dedicated to re-evaluating function 2.** The driver imports DPCs, PnP notifications, power-setting callbacks, and creates a system thread, but there is **no** `KeSetTimer` / `ExSetTimer` / `KeDelayExecutionThread` / WDF timer import. Multiple call sites alone do **not** imply polling.

Observed guest mailbox behavior (two REQ frames then silence) is **consistent with** on-demand / one-shot callback evaluation, not continuous UART polling. Silence still does not prove the platform accepted the responses.

---

## Shared primitives

| Symbol (addr) | Role |
|---|---|
| `0x1400014C0` | Central `_DSM` evaluate (`DsmEval`). Callers set `edx` = revision, `r8d` = function. |
| `0x14003B3C8` | CFG / `guard_dispatch_icall` — nearly all indirect callback invokes go through this. |
| Object `+0x1C8` | Function pointer: either `0x140019030` (rev `0x100`) or `0x140019850` (rev `0x200`). |
| Object `+0x1D0` | Sibling pointer: `0x140019310` or `0x140019D00` (rev `0x200` table builder → site `0x140019F03`). |
| Object `+0x1C0` / `+0x1C1` | Capability / enable flags written when those pointers are installed. |
| `0x140003FD0` | `PsCreateSystemThread` start routine (worker). |
| `0x140003F40` | Increments wake counter at `ctx+0xA4`, then `KeSetEvent(ctx+0x2E0)`. |

Worker thread creation (init path):

```text
0x1400055CE  lea rax, [0x140003FD0]          ; StartRoutine
0x140005602  call PsCreateSystemThread
```

Worker wait loop (runtime, **not** timed):

```text
0x140004040  xor r9d,r9d
0x14000404B  lea rcx, [rdi+0x2E0]           ; KEVENT
0x140004054  call KeWaitForSingleObject
...
0x1400040F4  cmp ebp, 1                     ; ebp = [rdi+0xA4]
0x1400040F7  jne 0x140004040                ; back to wait if counter != 1
0x14000413F  call 0x140023C80               ; may invoke [obj+0x1C8]
0x14000414A  jmp 0x140004040
```

Event signal (callers include post-`IoRegisterPlugPlayNotification` success paths at `0x1400049F4` and `0x140004CA9`):

```text
0x140003F7F  inc eax / mov [rbx+0xA4], eax
0x140003F96  lea rcx, [rbx+0x2E0]
0x140003FA2  call KeSetEvent
```

---

## Call site 1 — `0x14000AD8E`

### Containing function

| Field | Value | Confidence |
|---|---|---|
| Function | `0x14000AD10`–`0x14000ADED` (RUNTIME_FUNCTION) | **High** |
| Call | `call 0x1400014C0` at `0x14000AD8E` | **High** |
| Revision / function | `edx=0x100`, `r8d=2` | **High** |

```text
0x14000AD74  mov edx, 0x100
0x14000AD83  mov r8d, 2
0x14000AD8E  call 0x1400014C0
```

Input is a single dword on the stack (`lea rax,[rsp+0x30]`); this is a **small** function-2 query, not the large Lenovo `0x200` / `0xF5`-sized payload.

### Callers / CFG

Direct `E8` callers of `0x14000AD10`:

| Site | Parent | Notes |
|---|---|---|
| `0x14000AC71` | `0x14000AC10` | Policy method; sets `r8b=2` before call |
| `0x14000AE78` | `0x14000AE10` | Alternate method; gated on `byte [rcx+0x60] >= 8` |

No further direct callers of `AC10`/`AE10`. They are installed as **vtable slots** during object setup:

```text
0x14000AB99  lea rax, [0x14000AC10]
             mov [rbx+0x20], rax
0x14000ABAF  lea rax, [0x14000AE10]
             mov [rbx+0x30], rax
```

(Parent setup function begins near `0x14000AAE0` / RF `0x14000AAFF`.)

### Init vs runtime

- **Install:** initialization of the policy object (once).  
- **Evaluate:** runtime, when those interface methods are invoked.

### Scheduling mechanisms

None local to this site (no timer/DPC/work-item in `AD10`). Trigger is whoever calls the `+0x20` / `+0x30` methods (unresolved at the external edge — likely IOCTL / internal policy apply).

### Periodic?

**No** evidence this site repeats on a timer. It runs only when the vtable methods run.

### Trigger conditions

1. Non-null device/context (`rdi`).  
2. Non-zero `dl` (capability / type byte passed into `AD10`).  
3. Parent `AC10`/`AE10` validation (null output buffer → error `0x3D`, etc.).  
4. On success, parses returned package expecting size/type fields (`0x10` / `0x4`) via helper `0x140009840`.

---

## Call site 2 — `0x140019103`

### Containing function

| Field | Value | Confidence |
|---|---|---|
| Function | `0x140019030`–`0x1400192DE` (approx.; large stack frame) | **High** |
| Call | `call 0x1400014C0` at `0x140019103` | **High** |
| Revision / function | `edx=0x100`, `r8d=2` | **High** |

```text
0x14000AD0  movl $0x84, [rsp+0x34]          ; length field
0x1400190F1  movq $0x20410, [rsp+0x50]      ; header seed
0x1400190FA  mov r8d, 2
0x140019103  call 0x1400014C0
```

### Registration

```text
0x140018F9B  lea rax, [0x140019030]
0x140018FA2  mov [r14+0x1C0], r13b
0x140018FA9  mov [r14+0x1C8], rax
0x140018FB0  lea rax, [0x140019310]
0x140018FB7  mov [r14+0x1D0], rax
```

(Parent RF `0x140018D8D` — capability table walk during subsystem init. No direct `E8` callers; reached from larger init.)

### Runtime invoke paths

**Path A — notification/work callback `0x140018820`** (registered via `0x140002CD0` at `0x140018634`):

```text
0x140018979  cmp byte ptr [rdi+0x1C1], 0
0x140018980  je  skip
0x140018982  mov rax, [rdi+0x1C8]
0x14001898C  call guard_dispatch_icall     ; → 19030 or 19850
```

**Path B — worker-driven `0x140023C80`** (from thread when wake counter `== 1`):

```text
0x140023D5B  cmp byte ptr [rbx+0x1C1], 0
0x140023D62  jne skip
0x140023D64  mov rax, [rbx+0x1C8]
0x140023D6E  call guard_dispatch_icall
```

Note opposite polarity of `+0x1C1` vs Path A (Path B fires when flag is **clear**).

### Init vs runtime

- **Install:** init (after capability enumeration).  
- **Evaluate:** runtime callbacks / worker.

### Scheduling

Indirectly tied to:

- `PsCreateSystemThread` + `KeWaitForSingleObject` / `KeSetEvent` worker.  
- `0x140002CD0` registration (builds a notify/work descriptor; trampoline `0x140002EB0` dispatches to the stored function — here `0x140018820`).  
- PnP registration paths that call `0x140003F40` after `IoRegisterPlugPlayNotification`.

**Not** a periodic timer.

### Periodic?

**No** fixed-period re-arm found. The worker may wake many times, but the `a4 == 1` branch that reaches `23C80` is a **specific counter value**, not an interval. Additional evaluates can still occur via Path A when notifications fire.

### Trigger conditions

1. Slots installed (`+0x1C8` non-null).  
2. Path A: `+0x1C1 != 0` after iterating related objects and OR-ing status bits into `sil`/`bpl`.  
3. Path B: worker wake with `[ctx+0xA4] == 1` and `+0x1C1 == 0`.  
4. Inside `19030`: prior indirect call with `edx=2` must succeed; response validated (`len>=4`, header `10 04`, size match).

---

## Call site 3 — `0x14001D0E8`

### Containing function

| Field | Value | Confidence |
|---|---|---|
| Function | `0x14001D070`–`0x14001D0FE` | **High** |
| Call | `call 0x1400014C0` at `0x14001D0E8` | **High** |
| Revision / function | `edx=0x100`, `r8d=2` | **High** |

```text
0x14001D0BA  movl $0xC, [rsp+0x30]
0x14001D0C2  movw $0x410, [rsp+0x38]
0x14001D0C9  movb $2, [rsp+0x3A]
0x14001D0D3  mov edx, 0x100
0x14001D0E2  mov r8d, 2
0x14001D0E8  call 0x1400014C0
```

### Registration

```text
0x140021C1D  cmp al, 0x26
0x140021C1F  jne install_1D070
0x140021C21  lea rax, [0x14001D100]        ; alternate when == 0x26
0x140021C28  test r8b, r8b
0x140021C2B  je keep_1D100
0x140021C2D  lea rax, [0x14001D070]
0x140021C34  mov [rcx+0x40], rax
```

### Callers

No direct `E8` callers; no `call [reg+0x40]` encoding found in `.text` with simple patterns. Invoke is almost certainly **indirect through the object’s `+0x40` slot** (CFG-protected), but the exact load/call site was **not** located in this pass.

### Init vs runtime

- **Install:** object construction / version branch (init).  
- **Evaluate:** presumed runtime when that object method runs (**unresolved invoker**).

### Scheduling / periodic?

No timer coupling found at this site. **Cannot** claim periodicity. Treat as event/method-driven until the `+0x40` invoker is mapped.

### Trigger conditions

1. Version byte `!= 0x26`, **or** `== 0x26` but secondary flag `r8b != 0` → installs `1D070` instead of `1D100`.  
2. Subsequent call of that method (conditions unknown).

**Confidence:** registration **high**; runtime trigger **low–medium**.

---

## Call site 4 — `0x140019F03`

### Containing function

| Field | Value | Confidence |
|---|---|---|
| Logical function | `0x140019D00` (continues through pdata-split fragments `0x140019DD8`, `0x140019EBD`) | **High** |
| Call | `call 0x1400014C0` at `0x140019F03` | **High** |
| Revision / function | `edx=0x200`, `r8d=2` | **High** |

RUNTIME_FUNCTION splits the body (`19D00`–`19DD8`, `19DD8`–`19EBD`, `19EBD`–`19F7C`), but control flow **falls through** from the table-build loop into the DSM evaluate. There are **no** separate external callers of `19EBD`.

```text
0x140019EF0  mov edx, 0x200
0x140019EFA  mov r8d, 2
0x140019F00  mov rcx, rbp                 ; device from globals+0x1D0
0x140019F03  call 0x1400014C0
```

Preceding loop builds up to **8** `0x1C`-sized records (`bl` incremented until `bl == 8` or iterator empty), then packs buffer `rsi` and evaluates.

### Registration

Sibling of site 5:

```text
0x1400197B8  lea rax, [0x140019850]        ; +0x1C8 (site 5)
0x1400197BF  mov [r14+0x1C8], rax
0x1400197C6  lea rax, [0x140019D00]        ; +0x1D0 (this site)
0x1400197CD  mov [r14+0x1D0], rax
```

Also sets `+0x1C0` / `+0x1C1` (flag byte derived from comparison vs `0x21` in the same epilogue region).

### Runtime invoke

From `0x140018820`:

```text
0x14001894F  test sil, sil
0x140018954  mov rax, [rdi+0x1D0]
0x14001895E  call guard_dispatch_icall     ; → 19D00 → 19F03
...
0x140018979  ; then possibly +0x1C8 as well
```

So one notification can evaluate **both** `+0x1D0` (this site) and `+0x1C8` (site 5) in sequence.

### Init vs runtime

Install at capability init; evaluate at runtime via Path A (and any other invoker of `+0x1D0`).

### Periodic?

**No.** Same event/callback machinery as site 2/5.

### Trigger conditions

1. Rev-`0x200` callbacks installed.  
2. `0x140018820` runs with `sil != 0` (bits OR’d while walking object list).  
3. Alloc of `0xF5`-byte output buffer succeeds.  
4. Optional per-entry iteration when `[rdi+4] != 0`.

---

## Call site 5 — `0x140019A1A`

### Containing function

| Field | Value | Confidence |
|---|---|---|
| Function | `0x140019850`–`0x140019A5C` | **High** |
| Call | `call 0x1400014C0` at `0x140019A1A` | **High** |
| Revision / function | `edx=0x200`, `r8d=2` | **High** |

```text
0x140019969  mov r8d, 2
0x14001996F  movl $0x1C1005, ...           ; packed header fields
...                                        ; large movups copy into Arg3 buffer
0x140019A15  mov edx, 0x200
0x140019A1A  call 0x1400014C0
```

This is the **Lenovo-relevant** large-buffer function-2 path (alloc size `0xF5`, revision `0x200`). On success it expects returned length `>= 0x15`; otherwise error `0x25`.

### Registration / invoke

Same as site 2’s slot machinery, but the **rev `0x200`** function pointer replaces / is installed instead of `19030` when the `0x1400195F6` init path completes successfully.

Invoke: Path A (`18820` when `+0x1C1 != 0`) and Path B (`23C80` when `+0x1C1 == 0` and worker counter `== 1`).

### Init vs runtime

Install during subsystem init; evaluate at runtime.

### Periodic?

**No** timer-based repeat. Event/callback only.

### Trigger conditions

1. Init selected the rev-`0x200` callback pair (`19850`/`19D00`).  
2. Runtime Path A and/or Path B as above.  
3. Pool alloc for output buffer succeeds; optional helper `0x140019A60` may refill before evaluate.  
4. `DsmEval` status checked; short responses rejected.

---

## Call graph (condensed)

```text
[Init: device/policy setup]
  └─ install AC10/AE10 at +0x20/+0x30 ──► AD10 ──► DsmEval func2 rev100   (site AD8E)

[Init: capability walk 18D8D / 195F6]
  ├─ +0x1C8 = 19030 (rev100) or 19850 (rev200)
  └─ +0x1D0 = 19310 or 19D00 (19D00 ends at site 19F03)

[Init: PsCreateSystemThread → 3FD0]
  └─ loop: KeWaitForSingleObject(event)
        └─ if wakeCounter==1: 23C80 ──(? +0x1C1==0)──► [+0x1C8] ──► 19030/19850

[PnP / notify success → 3F40]
  └─ inc wakeCounter; KeSetEvent(event)

[Notify register 2CD0 ← 18634]
  └─ stores callback 18820
        ├─ [+0x1D0] ──► 19D00 ──► DsmEval func2 rev200   (site 19F03)
        └─ [+0x1C8] ──► 19850/19030 ──► DsmEval func2     (sites 19A1A / 19103)

[Object ctor 21Cxx]
  └─ [+0x40] = 1D070 or 1D100 ──► (invoker TBD) ──► DsmEval func2 rev100 (site 1D0E8)
```

---

## Periodic polling vs event-driven

| Hypothesis | Evidence | Result |
|---|---|---|
| Periodic `KeSetTimer` / WDF timer re-evaluates func2 | No such imports; no LEA of DSM2 wrappers from timer DPCs | **Rejected** |
| Worker thread polls on a sleep interval | Worker uses `KeWaitForSingleObject` with event; no `KeDelayExecutionThread` | **Rejected** as polling |
| Event-driven evaluates (PnP / notify / work callback / worker wake) | Thread + `KeSetEvent`; `IoRegisterPlugPlayNotification`; `2CD0` notify registration; vtable callbacks | **Supported** |
| Multiple call sites ⇒ polling | Sites are alternate revisions / roles (policy vs controller vs table sync) | **Do not infer polling** |
| DPC path evaluates func2 | `KeInitializeDpc` uses `0x1400083E0` / `0x140020330` (bus/table work); no edge to `14C0` func2 found | **Unlinked** to func2 in this pass |
| Power callbacks evaluate func2 | `PoRegisterPowerSettingCallback` registers `0x140005A60` / `0x140005BE0`; `5BE0` is nearly a stub; no DSM2 call found | **Unlinked** |

**Conclusion:** Function 2 evaluation is **event-driven / on-demand**. A path may run **more than once** if multiple events fire or if both `+0x1D0` and `+0x1C8` run in one notification, but that is **not** periodic polling.

---

## Relation to two mailbox snapshots

Static RE predicts bursts when:

1. Rev-`0x200` init installs `19850` + `19D00`, and  
2. A single `18820` notification invokes **both** slots (two `_DSM` function-2 evaluations → two UPDT/SNAP mailbox transactions), **or**  
3. Worker Path B plus a notification each fire once.

That matches “exactly two requests then idle” **without** requiring a poll loop. It does **not** by itself prove firmware/proxy acceptance.

---

## Confidence summary

| Claim | Confidence |
|---|---|
| Five listed sites call `0x1400014C0` with function 2 | **High** |
| `19A1A` / `19F03` are rev `0x200`; others rev `0x100` | **High** |
| `19F03` is inside logical function `19D00` | **High** |
| `+0x1C8`/`+0x1D0` are the primary runtime entry points for controller func2 | **High** |
| Worker is event-wait based, not timer-polled | **High** |
| No dedicated periodic func2 poller in this binary | **High** (absence of timer APIs + no xref) |
| Exact external trigger of `AC10`/`AE10` | **Medium** |
| Exact invoker of `1D070` (`+0x40`) | **Low–medium** |
| Which guest event produced the two live mailbox frames | **Medium** (consistent, not proven) |

---

## Unresolved questions

1. What user-mode / nvlddmkm / IOCTL edge calls policy methods `AC10`/`AE10`?  
2. Where is `call [reg+0x40]` (or equivalent) for `1D070`?  
3. Full semantics of wake counter `ctx+0xA4` (why the `== 1` special case vs later values)?  
4. Precise meaning of `+0x1C1` polarity difference between `18820` and `23C80`.  
5. Does `0x140019850` ever re-enter on a cadence from usermode power/thermal clients, or only from the paths mapped here?  
6. Dynamic confirmation: breakpoints on `14C0` with `r8d==2` during a live guest session to attribute each mailbox SEQN to a specific site.

---

## Method notes

- Disassembly: `objdump -d` on `artifacts/nvpcf/nvpcf.sys`.  
- Cross-refs: scan for `E8` relative calls, `48/4C 8D` LEAs, IAT `FF15`, RUNTIME_FUNCTION bounds via `pefile`.  
- Driver / AML / VM XML / proxy / host configuration were **not** modified.
