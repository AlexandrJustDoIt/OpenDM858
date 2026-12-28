# Starting a meter from RAM

In FEL mode the Allwinner boot ROM takes programs over USB. These scripts load our loader, the kernel and the initramfs
into the meter's RAM that way and start them. Nothing is installed: the loaders and the boot slots stay as they are,
and a power cycle boots what the eMMC holds. The system it starts keeps its settings in the data partition
(`/data/opendm858`); one made by `test-image.sh` writes nothing at all.

| File | What |
|---|---|
| `fel-boot.sh` | loads and starts it all; `IMG=` boots an install image as an installed meter does |
| `fel-cycle.sh` | the whole way from the running stock system: `reboot efex` over adb, `fel-boot.sh`, the console in a log |
| `test-image.sh` | a copy of an initramfs to try a change with, below |
| `uart-capture.sh`, `uart-key.sh`, `uart-react.sh` | the serial console: log it, type into it, press a key the moment a prompt shows |

```sh
adb shell reboot efex                               # from the stock; the USB shows 1f3a:efe8
src/fel/fel-boot.sh

METER=<meter> src/fel/fel-cycle.sh /tmp/uart.log    # or both in one, with the console in the log
```

The way there step by step - ADB, FEL, the UART, troubleshooting, safety - is in
[docs/dm858-fel-from-stock.md](../../docs/dm858-fel-from-stock.md).

What happens: the SPL sets up the DRAM and returns to FEL; the script writes the kernel at `0x42000000`, the DTB at
`0x43000000`, the initramfs at `0x43400000` and a uEnv at `0x43100000` (U-Boot's standard addresses,
`src/install/layout.env`), then runs U-Boot (`0x4a000000`). U-Boot's own `bootcmd` boots the image in the recovery slot
(p10); started over FEL it imports the uEnv, whose `bootcmd` runs `bootz` on the loaded images instead. Busybox init
starts `opendm858`, which draws the meter on the panel (`--display`, KMS). The boot console goes to the panel too
(`console=tty0`) once the DRM driver is up, and to UART0 throughout.

## A test image

To try a change on a meter without writing its eMMC, boot a test copy of the initramfs; for a change that could cut the
meter off - the network, the kernel, the init script - or on a meter that nobody can power-cycle, add the FEL guard:

```sh
src/fel/test-image.sh                  # src/fel/out/initramfs.cpio.zst: the eMMC read-only
GUARD_NET=1 src/fel/test-image.sh      # and the FEL guard
INITRAMFS=src/fel/out/initramfs.cpio.zst src/fel/fel-boot.sh
```

The copy sets the eMMC read-only before anything mounts it (`/data` still reads). With `GUARD_NET=1` it also reboots
the meter into FEL when this machine gives no answer in the first 120 s after the kernel starts, or none for 20 s after
one (`GUARD_HOST`, `GUARD_FIRST`, `GUARD_QUIET`; `touch /tmp/guard-off` on the meter pauses it). In FEL the meter waits
for the next `fel-boot.sh`. The guard is for the test it covers: on a meter left running, any short gap in the network
(this machine asleep, a link renewed) sends it to FEL, dark until the next `fel-boot.sh`.
