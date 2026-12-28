# The stock loader

`dm858-stock-loader.img` is Rigol's boot loader as it comes on every DM858 and DM858E: the first 4 MiB of the eMMC of a
stock meter. It holds no part of the stock system and no calibration.

Every install keeps a copy of the meter's own, and *System → Starts with: Stock* finds that one by itself. This file is
for a meter that says *no stock loader backup*. Give it one of two ways:

- **On a USB stick.** Copy the file to the stick's top folder under the name `opendm858-stock-loader.img` and plug the
  stick into the meter.
- **Over ssh**, with the address the meter shows under *Settings → Network*:

  ```sh
  ssh root@<meter> "cat > /data/opendm858/opendm858-stock-loader.img" < dm858-stock-loader.img
  ```

Then tap *Stock* beside *Starts with* again and restart the meter. It checks the file before it writes, and it writes
from sector 16 on: before that the file holds the partition table of the meter it came from, and yours keeps its own.
OpenDM858 stays in the recovery slot; *Starts with: OpenDM858* takes it back.

`sha256sum -c SHA256SUMS` checks the download. How the two loaders start the meter, and what is written where:
[docs/dm858-boot.md](../../docs/dm858-boot.md#back-to-the-stock-loader).
