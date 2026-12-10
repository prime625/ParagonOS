# ParagonOS 0.6.0 — Storage Foundation

## Included

- VirtIO-MMIO v2 block-device discovery on the QEMU AArch64 `virt` machine.
- Negotiation of the mandatory `VIRTIO_F_VERSION_1` feature.
- A polling split virtqueue with statically allocated, page-aligned DMA structures.
- 512-byte sector read/write operations exposed through the device registry.
- A QEMU raw disk image attached as `virtio-blk0` in GitHub Actions.
- A reboot persistence check: the first boot writes a marker to sector 7; the second boot must read the same marker.

## Current limitations

- This is a polling, single-queue driver; it does not use device interrupts.
- The driver currently supports 512-byte sectors and one request at a time.
- The existing VFS remains RAM-backed. This milestone establishes and tests the block layer; it does **not** yet mount a persistent filesystem or make shell files survive reboot.
- Only the QEMU VirtIO-MMIO block device is supported. Physical eMMC/UFS/NVMe drivers are future work.
- The marker test reserves sector 7 of the CI test image. Do not use that test image for user data.

## QEMU

The CI workflow creates a 16 MiB raw image, attaches it through `virtio-blk-device`, boots ParagonOS, then boots it again with the same image and verifies the marker survived.
