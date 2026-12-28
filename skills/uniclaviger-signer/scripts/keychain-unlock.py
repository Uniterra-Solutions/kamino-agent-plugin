#!/usr/bin/env python3
"""Safely unlock the independent uniclaviger-signer from a macOS Keychain item.

The helper reads one fixed generic-password item with the macOS `security`
CLI, holds the value only in process memory, and passes it to
`uniclaviger-signer unlock` through an anonymous pipe inherited as a numeric file
descriptor. It never accepts the secret as an argument, environment variable,
or file, never writes it to disk, and never prints subprocess output.

This is an optional operator helper outside the CLI and Signer Host. The
Signer Host still receives the passphrase only through `unlock --passphrase-fd`
and keeps its own locked/unlocked state, idle timeout, and failure limits.
"""

from __future__ import annotations

import os
import resource
import shutil
import signal
import stat
import subprocess
import sys
import time

KEYCHAIN_SERVICE = "uniclaviger-signer-unlock"
KEYCHAIN_ACCOUNT = "signer-key-passphrase"
DEFAULT_TIMEOUT_SECS = 15
MIN_TIMEOUT_SECS = 1
MAX_TIMEOUT_SECS = 60
MAX_PASSPHRASE_BYTES = 1024
MAX_SIGNER_OUTPUT_BYTES = 64

EXIT_FAILURE = 1
EXIT_USAGE = 2


class HelperError(Exception):
    """Fixed, non-secret error token reported on stderr."""

    def __init__(self, token: str, exit_code: int = EXIT_FAILURE) -> None:
        super().__init__(token)
        self.token = token
        self.exit_code = exit_code


def fail(token: str, exit_code: int = EXIT_FAILURE):
    raise HelperError(token, exit_code)


def print_usage() -> None:
    print(
        "usage: keychain-unlock.py --control-socket <absolute-path> "
        "[--timeout-secs <1..=60>] [--signer-bin <path>]\n"
        "\n"
        "Reads the fixed macOS Keychain generic password "
        f"(service={KEYCHAIN_SERVICE}, account={KEYCHAIN_ACCOUNT}) and sends it once to\n"
        "`uniclaviger-signer unlock --control-socket <path> --passphrase-fd <fd>` over an\n"
        "anonymous pipe. Never accepts a passphrase argument, environment variable, or file.\n"
        "On any failure it exits non-zero, does not retry, and does not call lock.\n"
    )


def wipe_bytearray(buf: bytearray) -> None:
    for index in range(len(buf)):
        buf[index] = 0
    buf.clear()


def validate_control_socket(path: str) -> None:
    if (
        not path
        or len(path.encode("utf-8")) > 107
        or not path.startswith("/")
        or "\x00" in path
        or any(character.isspace() for character in path)
    ):
        fail("control_socket_unavailable")
    try:
        metadata = os.lstat(path)
    except OSError:
        fail("control_socket_unavailable")
    if not stat.S_ISSOCK(metadata.st_mode):
        fail("control_socket_unavailable")


def resolve_executable(name: str, option: str | None) -> str:
    if option is not None:
        if not option or "\x00" in option or not os.path.isabs(option):
            fail("invalid_arguments", EXIT_USAGE)
        path = option
    else:
        found = shutil.which(name)
        if found is None:
            fail(
                "security_unavailable"
                if name == "security"
                else "signer_binary_unavailable"
            )
        path = found
    if not os.path.isfile(path) or not os.access(path, os.X_OK):
        fail(
            "security_unavailable"
            if name == "security"
            else "signer_binary_unavailable"
        )
    return path


def kill_process_group(process: subprocess.Popen[bytes]) -> None:
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        try:
            process.kill()
        except ProcessLookupError:
            pass


def wait_bounded(
    process: subprocess.Popen[bytes], timeout: float
) -> tuple[bytes, bytes] | None:
    try:
        stdout, stderr = process.communicate(timeout=max(timeout, 0.001))
        return stdout, stderr
    except subprocess.TimeoutExpired:
        kill_process_group(process)
        try:
            process.communicate(timeout=1.0)
        except (subprocess.TimeoutExpired, OSError):
            process.kill()
            try:
                process.wait(timeout=1.0)
            except (subprocess.TimeoutExpired, OSError):
                pass
        return None


def read_keychain_value(security_bin: str, deadline: float) -> bytearray:
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        fail("keychain_timeout")
    try:
        process = subprocess.Popen(
            [
                security_bin,
                "find-generic-password",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                KEYCHAIN_ACCOUNT,
                "-w",
            ],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            close_fds=True,
            start_new_session=True,
        )
    except OSError:
        fail("keychain_read_failed")
    result = wait_bounded(process, remaining)
    if result is None:
        fail("keychain_timeout")
    stdout, _ = result
    if process.returncode != 0:
        fail("keychain_read_failed")
    raw = bytearray(stdout)
    del stdout
    # Drop the single line terminator added by `security -w`. Internal line
    # breaks, NUL bytes, empty values, and overlong values are rejected.
    if raw.endswith(b"\n"):
        del raw[-1]
    if (
        not raw
        or len(raw) > MAX_PASSPHRASE_BYTES
        or b"\x00" in raw
        or b"\n" in raw
        or b"\r" in raw
    ):
        wipe_bytearray(raw)
        fail("keychain_value_invalid")
    return raw


def unlock_signer(
    signer_bin: str,
    control_socket: str,
    passphrase: bytearray,
    deadline: float,
) -> None:
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        wipe_bytearray(passphrase)
        fail("unlock_timeout")
    try:
        read_fd, write_fd = os.pipe()
    except OSError:
        wipe_bytearray(passphrase)
        fail("unlock_failed")
    process: subprocess.Popen[bytes] | None = None
    try:
        try:
            process = subprocess.Popen(
                [
                    signer_bin,
                    "unlock",
                    "--control-socket",
                    control_socket,
                    "--passphrase-fd",
                    str(read_fd),
                ],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                close_fds=True,
                pass_fds=(read_fd,),
                start_new_session=True,
            )
        except OSError:
            fail("unlock_failed")
        try:
            os.close(read_fd)
            read_fd = -1
        except OSError:
            pass
        payload = bytearray(passphrase)
        wipe_bytearray(passphrase)
        payload.append(0x0A)
        write_failed = False
        try:
            view = memoryview(payload)
            try:
                offset = 0
                while offset < len(view):
                    try:
                        written = os.write(write_fd, view[offset:])
                    except InterruptedError:
                        continue
                    if written <= 0:
                        write_failed = True
                        break
                    offset += written
            finally:
                view.release()
        except OSError:
            write_failed = True
        finally:
            wipe_bytearray(payload)
            try:
                os.close(write_fd)
            except OSError:
                pass
            write_fd = -1
        if write_failed:
            kill_process_group(process)
            wait_bounded(process, 0.5)
            fail("unlock_failed")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            kill_process_group(process)
            wait_bounded(process, 0.5)
            fail("unlock_timeout")
        result = wait_bounded(process, remaining)
        if result is None:
            fail("unlock_timeout")
        stdout, _ = result
        if (
            process.returncode != 0
            or len(stdout) > MAX_SIGNER_OUTPUT_BYTES
            or stdout != b"unlocked\n"
        ):
            fail("unlock_failed")
    finally:
        wipe_bytearray(passphrase)
        if read_fd >= 0:
            try:
                os.close(read_fd)
            except OSError:
                pass
        if write_fd >= 0:
            try:
                os.close(write_fd)
            except OSError:
                pass


def parse_args(argv: list[str]) -> tuple[str | None, int, str | None]:
    control_socket: str | None = None
    timeout_secs = DEFAULT_TIMEOUT_SECS
    timeout_set = False
    signer_bin: str | None = None
    signer_bin_set = False
    index = 0
    while index < len(argv):
        argument = argv[index]
        if argument in ("-h", "--help"):
            print_usage()
            raise SystemExit(0)
        if argument in ("--control-socket", "--timeout-secs", "--signer-bin"):
            if index + 1 >= len(argv):
                fail("invalid_arguments", EXIT_USAGE)
            value = argv[index + 1]
            index += 2
            if argument == "--control-socket":
                if control_socket is not None:
                    fail("invalid_arguments", EXIT_USAGE)
                control_socket = value
            elif argument == "--timeout-secs":
                if timeout_set:
                    fail("invalid_arguments", EXIT_USAGE)
                timeout_set = True
                try:
                    timeout_secs = int(value, 10)
                except ValueError:
                    fail("invalid_arguments", EXIT_USAGE)
                if not (MIN_TIMEOUT_SECS <= timeout_secs <= MAX_TIMEOUT_SECS):
                    fail("invalid_arguments", EXIT_USAGE)
            else:
                if signer_bin_set:
                    fail("invalid_arguments", EXIT_USAGE)
                signer_bin_set = True
                signer_bin = value
            continue
        fail("invalid_arguments", EXIT_USAGE)
    if control_socket is None:
        fail("invalid_arguments", EXIT_USAGE)
    return control_socket, timeout_secs, signer_bin


def harden_process() -> None:
    try:
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    except (ValueError, OSError):
        fail("helper_setup_failed")


def main(argv: list[str]) -> int:
    if sys.platform != "darwin":
        print("keychain-unlock: unsupported_platform", file=sys.stderr)
        return EXIT_FAILURE
    try:
        control_socket, timeout_secs, signer_option = parse_args(argv)
        assert control_socket is not None
        harden_process()
        validate_control_socket(control_socket)
        security_bin = resolve_executable("security", None)
        signer_bin = resolve_executable("uniclaviger-signer", signer_option)
        deadline = time.monotonic() + timeout_secs
        passphrase = read_keychain_value(security_bin, deadline)
        try:
            unlock_signer(signer_bin, control_socket, passphrase, deadline)
        finally:
            wipe_bytearray(passphrase)
    except HelperError as error:
        print(f"keychain-unlock: {error.token}", file=sys.stderr)
        return error.exit_code
    except SystemExit as exit_error:
        code = exit_error.code
        return code if isinstance(code, int) else 0
    except Exception:
        print("keychain-unlock: helper_failed", file=sys.stderr)
        return EXIT_FAILURE
    print("unlocked")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
