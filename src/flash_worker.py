"""Run one esptool connection for identity, writing, verification and reset."""

import hashlib
import json
import pathlib
import sys
import tempfile
import zipfile
from contextlib import ExitStack
from types import SimpleNamespace

import esptool
from esptool import cmds

MAX_SIZE = 50 * 1024 * 1024


def offset(value):
    number = int(value, 16) if isinstance(value, str) else value
    if not isinstance(number, int) or not 0 <= number < (1 << 32) or number % 4096:
        raise ValueError("分段地址须为 4 KiB 对齐的有效十六进制地址")
    return number


def collect_parts(image, directory, start):
    if image.suffix.lower() != ".zip":
        return [(offset(start), image, image.stat().st_size)]
    parts = []
    with zipfile.ZipFile(image) as archive:
        try:
            manifest = archive.getinfo("jimi-manifest.json")
        except KeyError:
            raise ValueError("ZIP 根目录缺少 jimi-manifest.json。可解压后逐个添加 BIN 并填写地址。") from None
        if manifest.file_size > 1024 * 1024:
            raise ValueError("固件清单过大")
        entries = json.loads(archive.read(manifest))
        if isinstance(entries, dict):
            entries = entries.get("parts")
        if not isinstance(entries, list) or not 1 <= len(entries) <= 64:
            raise ValueError("ZIP 固件缺少有效分段")
        total = 0
        for index, entry in enumerate(entries):
            name = entry.get("file") or entry.get("name")
            if not isinstance(name, str) or not name.lower().endswith(".bin"):
                raise ValueError("固件清单中的分段必须为 BIN")
            member = archive.getinfo(name)
            total += member.file_size
            if total > MAX_SIZE or member.file_size == 0:
                raise ValueError("分段内容为空或超出 50 MiB")
            data = archive.read(member)
            if entry.get("size", len(data)) != len(data):
                raise ValueError("分段大小与清单不一致")
            if entry.get("sha256") and hashlib.sha256(data).hexdigest() != entry["sha256"].lower():
                raise ValueError("分段 SHA-256 校验失败")
            target = pathlib.Path(directory) / f"part-{index}.bin"
            target.write_bytes(data)
            parts.append((offset(entry["offset"]), target, len(data)))
    return sorted(parts)


def write_and_verify(chip, args, parts):
    # esptool compares the returned digest with the exact bytes it wrote. Some ROMs
    # can skip that check, so require a digest response for every padded segment.
    pending = {(address, (length + 3) & ~3) for address, _, length in parts}
    flash_md5sum = chip.flash_md5sum

    def track_digest(address, size):
        print(f"正在校验 Flash · 0x{address:X}", flush=True)
        digest = flash_md5sum(address, size)
        pending.discard((address, size))
        return digest

    chip.flash_md5sum = track_digest
    try:
        cmds.write_flash(chip, args)
    finally:
        chip.flash_md5sum = flash_md5sum
    if pending:
        addresses = ", ".join(f"0x{address:X}" for address, _ in sorted(pending))
        raise ValueError(f"缺少 Flash 摘要校验结果：{addresses}")


def run(config_path):
    config_path = pathlib.Path(config_path)
    config = json.loads(config_path.read_text(encoding="utf-8"))
    if not esptool.__version__.startswith("4."):
        raise ValueError("请使用 ESP-IDF 自带的 esptool 4.x")
    print("正在预检固件与分段", flush=True)
    with tempfile.TemporaryDirectory(dir=config_path.parent) as stage:
        if config.get("parts"):
            parts = [(offset(part["offset"]), pathlib.Path(part["image"]), part["size"])
                     for part in config["parts"]]
            if any(file.stat().st_size != size for _, file, size in parts):
                raise ValueError("分段文件大小已变化，请重新选择")
        else:
            image = pathlib.Path(config["image"])
            if not 0 < image.stat().st_size <= MAX_SIZE:
                raise ValueError("固件大小须大于 0 且不超过 50 MiB")
            if config.get("sha256") and hashlib.sha256(image.read_bytes()).hexdigest() != config["sha256"].lower():
                raise ValueError("固件 SHA-256 校验失败")
            parts = collect_parts(image, stage, config["offset"])
        end = 0
        for address, _, length in parts:
            if address < end:
                raise ValueError("固件分段的擦除范围重叠")
            end = address + ((length + 4095) // 4096) * 4096
            if end > (1 << 32):
                raise ValueError("固件写入地址超出范围")

        print("固件预检通过", flush=True)
        print("JIMI_PREFLIGHT_READY", flush=True)
        if sys.stdin.readline().strip() != "WRITE":
            return
        print("正在读取芯片 Base MAC", flush=True)
        chip = esptool.detect_chip(port=config["port"], baud=115200, connect_attempts=3)
        try:
            mac = ":".join(f"{byte:02X}" for byte in (chip.read_mac() or ()))
            if mac != config["mac"]:
                raise ValueError(f"目标 MAC 不一致，已停止写入：{mac}")
            print(f"已核对 {config['port']} · {chip.CHIP_NAME} · {mac}", flush=True)
            if chip.secure_download_mode or chip.get_flash_encryption_enabled() or chip.get_secure_boot_enabled():
                raise ValueError("当前设备启用了安全下载、Flash 加密或安全启动，需要专用的签名烧录流程")
            chip = chip.run_stub()
            size = cmds.detect_flash_size(chip)
            if not size:
                raise ValueError("无法确认设备 Flash 容量")
            capacity = cmds.flash_size_bytes(size)
            for address, payload, length in parts:
                end = address + ((length + 4095) // 4096) * 4096
                if end > capacity:
                    raise ValueError("固件写入范围超出设备 Flash")
                if config.get("mode") == "OTA":
                    with payload.open("rb") as f:
                        header = f.read(24)
                    if len(header) != 24 or header[0] != 0xE9 or int.from_bytes(header[12:14], "little") != chip.IMAGE_CHIP_ID:
                        raise ValueError("OTA 镜像的芯片型号不匹配")
            chip.flash_set_parameters(capacity)
            # esptool 4's command wrapper initializes the loader again. Keep every
            # operation on the already identified connection and never reopen for a write.
            chip.WRITE_FLASH_ATTEMPTS = 1
            with ExitStack() as files:
                args = SimpleNamespace(
                    addr_filename=[(address, files.enter_context(payload.open("rb")))
                                   for address, payload, _ in parts],
                    flash_size="keep", flash_mode="keep", flash_freq="keep",
                    compress=True, no_compress=False, no_stub=False, force=False,
                    encrypt=False, encrypt_files=None, erase_all=False,
                )
                print("开始写入固件", flush=True)
                write_and_verify(chip, args, parts)
                print("Flash 校验通过", flush=True)
            chip.hard_reset()
            print("校验通过，设备已复位", flush=True)
        finally:
            chip._port.close()


if __name__ == "__main__":
    try:
        run(sys.argv[1])
    except Exception as error:
        print(f"烧录停止：{error}", flush=True)
        sys.exit(1)
