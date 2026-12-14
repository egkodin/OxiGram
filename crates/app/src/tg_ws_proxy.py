"""Start the pinned Flowseal proxy and report its endpoint over a private pipe."""

import asyncio
import logging
import os
import sys
import threading


def exit_on_parent_close():
    os.read(sys.stdin.fileno(), 1)
    os._exit(0)


async def run(bridge):
    task = asyncio.create_task(bridge._run())
    while bridge._server_instance is None and not task.done():
        await asyncio.sleep(0.01)
    if task.done():
        await task
        return

    # Keep the same port if Flowseal's listener watchdog rebinds the socket.
    config = bridge.proxy_config
    config.port = bridge._server_instance.sockets[0].getsockname()[1]
    sys.stdout.buffer.write(f"READY {config.port} dd{config.secret}\n".encode("ascii"))
    sys.stdout.buffer.flush()
    await task


def main():
    from proxy import __version__, tg_ws_proxy as bridge

    if __version__ != "1.12.0":
        raise RuntimeError("tg-ws-proxy version 1.12.0 is required")
    logging.disable(logging.CRITICAL)
    config = bridge.proxy_config
    config.host = "127.0.0.1"
    config.port = 0
    config.fallback_cfproxy = False
    # Flowseal 1.12.0 starts the public domain refresh even with CF disabled.
    bridge.start_cfproxy_domain_refresh = lambda: None
    if sys.argv[1] == "test-dc":
        config.force_test_dc = True
        config.dc_redirects = {}
    elif sys.argv[1] == "check":
        config.dc_redirects = {}
        # A local health check must never relay a request to Telegram.
        async def close_connection(_reader, writer, _secret):
            writer.close()
            await writer.wait_closed()

        bridge._handle_client = close_connection
    asyncio.run(run(bridge))


threading.Thread(target=exit_on_parent_close, daemon=True).start()
main()
