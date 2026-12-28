# DMA on the DM858

**Nothing on the DM858 moves its data through the SoC's DMA controller: the Ethernet and the HY3131's SPI both use
the CPU, on purpose.** Both were measured on the unit; this page records what was found, so that the work is not
repeated without new facts. Every figure is from 2026-12-10, a DM858 booted from RAM over FEL, mainline Linux 6.12.

## The DMA controller

The R40's DMA controller (`dma-controller@1c02000`, mainline driver `sun6i-dma`, the A64's settings) has 16 physical
channels. A peripheral's transfers are paced by its request line; the lines are in Table 3-3 of the R40 User Manual
([docs/datasheet/Allwinner_R40_User_Manual_V1.0.pdf](../datasheet/Allwinner_R40_User_Manual_V1.0.pdf)), the same
numbers as source and as destination:

| Line | Peripheral |
| --- | --- |
| 1 | SDRAM |
| 8-15 | UART0-7 |
| 19 | Audio Codec (ADC, DAC) |
| 20 | CIR0 (infrared) |
| 21 | CIR1 |
| **22** | **EMAC (RX, TX)** |
| 24-27 | SPI0-3 |

Lines 19 and 20 are not the EMAC's: a transfer on them waits for the audio codec or the IR receiver.

As nothing uses it, its driver is not among the kernel's settings (`src/kernel/sunxi/dm858_defconfig`).

## Ethernet (EMAC)

### The CPU copy is not a bottleneck

16 MiB over TCP (`nc`), md5-checked at both ends, the app stopped:

| | Throughput | CPU per full frame |
| --- | --- | --- |
| Send | 10.9 MB/s (~87 Mbit/s) | 11 us: the writes into the TX FIFO are posted |
| Receive | 11.4 MB/s (~91 Mbit/s) | 37 us: every read of the RX FIFO stalls the CPU |

The Remote UI sends 1-3 MB/s, which costs the copy 1-3 % of one core. With the app drawing at the same time a
transfer is slower (about 3 MB/s); a throughput measured through the Remote UI measures its encoding as much as the
link.

### The FIFO's own DMA modes do not work with this DMA controller

The EMAC has a DMA mode for each FIFO (`EMAC_TX_MODE` bit 1, `EMAC_RX_CTL` bit 2). With the R40's DMA controller on
line 22:

- **Transmit DMA mode:** the FIFO ignores the DMA's writes; the frame sent is what the slot held before (stale frames,
  captured on the wire).
- **Receive DMA mode:** the FIFO stops advancing; every word the DMA reads is the frame header the CPU read last.
  Mainline `sun4i-emac` sets this bit for every DMA receive, so `dmas` on the EMAC node with the stock driver breaks
  the reception of full-size frames.
- **Both bits clear (CPU mode):** the DMA moves the data register a word at a time, paced by line 22, and the data is
  right in both directions (md5). The memory side may be 2 bytes wide, as a frame starts two bytes into a word.

### What DMA costs

Measured in CPU mode, with the receive fixes and the `sun6i-dma` change below (CPU = what the transfer took from an
idle-priority load on every core, so interrupt handlers count):

| 16 MiB | CPU copy | DMA |
| --- | --- | --- |
| Receive, full frames | 954-1000 ms | 776-797 ms (-20 %) |
| Receive, 714-byte frames | 1562-1569 ms | 1484-1506 ms (-4 %) |
| Receive, 304-byte frames | 3270-3282 ms | 3030-3525 ms, the transfer often slower |
| Send, full frames | 444-447 ms | 420-458 ms (the same) |
| Send, 714-byte frames | 549-559 ms | 627-664 ms (+15-20 %) |

- A dmaengine transfer costs about 6.5 us to start and 1-3 us to finish, plus its interrupt and its tasklet: as much
  as the send copy of a full frame. The EMAC has no descriptor ring - one data register feeds two single-frame TX
  slots, and received frames leave one FIFO in turn - so every frame is a transfer of its own, and nothing amortizes
  that cost.
- Sending, DMA can at best tie with the copy, and loses below full frames.
- Receiving, DMA wins for full frames only: small frames at line rate (304 bytes: one every 24 us) come too fast for
  a transfer each.

### What receive DMA needs (not in the tree)

In `sun4i-emac`:

- the FIFO in CPU mode (see above);
- whole words: the transfer moves `round_up(len, 4)` bytes, as the CPU copy reads them, and the memory side as wide as
  the buffer's alignment allows;
- the completion under the device lock (mainline's races the interrupt handler on the interrupt mask), reading the
  frames that came meanwhile at once;
- a stop or a transmit timeout dropping the transfer in flight and starting none until its callback is done (mainline
  leaves reception off for good after a reset during a transfer), and a reset clearing the TX slots' bookkeeping.

In `sun6i-dma`:

- start a transfer in `issue_pending` when a physical channel is free, and finish it in the interrupt handler. Stock,
  every transfer goes through the tasklet twice (`issue_pending` only queues it, the interrupt only marks it done),
  each run walking all 64 virtual channels: receiving 16 MiB by DMA then took 1.2-4.3 s against 1.5 s copying;
- the shared interrupt-enable register written under the device lock, and the virtual channel's physical one read
  under its lock, now that channels change hands outside the tasklet;
- a bug, upstream too: the interrupt handler looks up `sdev->pchans + j` for the second status register, so the
  completions of channels 8-15 go to channels 0-7.

All of this together gives the -20 % above, for large downloads to the meter only, while the Remote UI is
send-heavy; and it changes the DMA engine under every other DMA user. That is why it is not merged (issue #37).

### What would make sending by DMA pay

A per-frame cost well under the copy's 11 us: a DMA channel programmed by the EMAC driver itself, with pre-built
descriptors and without dmaengine (which owns the controller). Not upstreamable, and worth about 1 % of a core at the
Remote UI's rates.

### The stock firmware

Rigol's 3.10 kernel copies Ethernet frames with the CPU as well: its DMA controller's interrupt count stays at 0 on a
running stock unit.

## SPI (HY3131)

`spi-sun6i` uses DMA only for a transfer longer than its 64-byte FIFO. The HY3131's are 2 to 18 bytes (2-byte
configuration writes, 3-byte register reads, 16-byte acquisitions), so DMA would never run. With
`dmas = <&dma 27>, <&dma 27>` on `spi3` a long transfer does go by DMA (2 interrupts for a passive 1 KB read); it is
left out as nothing uses it, and without it `spi-sun6i` logs "Failed to request TX/RX DMA channel" at boot.

The 74HC595 that switches the relays is bit-banged over GPIO (PE8-PE10), and the front-panel MCU is on a UART
(`ttyS3`): neither is on SPI.

## Measuring it again

- **CPU:** one busy loop per core at `SCHED_IDLE`, pinned with `taskset`, counting its rounds over a fixed window; a
  transfer inside the window takes the difference from an idle window. `/proc/stat` cannot be used: this kernel
  samples CPU time at timer ticks, and a tick never lands inside an interrupt handler, where the receive copy runs.
- **Data:** md5 at both ends; and a raw-socket capture on the host to see what reaches the wire (the stale frames of
  the transmit DMA mode showed only there).
- **Frame sizes:** compare several; `TCP_MAXSEG` on the sender sets the segment size, and the meter's MTU moves frames
  across the receive threshold (`rxlen >= mtu`).
- **A/B on one boot:** test-only module parameters that switch the paths at runtime.
- **Safety:** a kernel or DTS change to the network goes into a test image with the FEL guard (`GUARD_NET=1
  src/kernel/sunxi/test-image.sh`): its init reboots into FEL when the host stops answering (`/sbin/reboot-efex`), which
  takes the stock loader in the eMMC. Without the guard, a meter that comes up without network can be reached only over
  the UART or by switching it off and on.
