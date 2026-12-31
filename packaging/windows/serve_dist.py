#!/usr/bin/env python3
"""Minimal local HTTP/1.1 range server for testing sortie-setup in CI."""
import http.server
import os
import re
import socketserver
import sys


class RangeHandler(http.server.SimpleHTTPRequestHandler):
    def send_head(self):
        path = self.translate_path(self.path)
        if not os.path.isfile(path):
            self.send_error(404)
            return None
        size = os.path.getsize(path)
        rng = self.headers.get("Range")
        f = open(path, "rb")
        if rng and rng.startswith("bytes="):
            m = re.match(r"bytes=(\d+)-(\d*)", rng)
            start = int(m.group(1))
            end = int(m.group(2)) if m.group(2) else size - 1
            end = min(end, size - 1)
            self.send_response(206)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            self.send_header("Content-Length", str(end - start + 1))
            self.send_header("ETag", '"ci"')
            self.end_headers()
            f.seek(start)
            self._limit = end - start + 1
            return f
        self.send_response(200)
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(size))
        self.send_header("ETag", '"ci"')
        self.end_headers()
        self._limit = size
        return f

    def copyfile(self, src, dst):
        rem = getattr(self, "_limit", None)
        while rem is None or rem > 0:
            chunk = src.read(65536 if rem is None else min(65536, rem))
            if not chunk:
                break
            dst.write(chunk)
            if rem is not None:
                rem -= len(chunk)


class ReusableServer(socketserver.TCPServer):
    allow_reuse_address = True


if __name__ == "__main__":
    os.chdir(sys.argv[1])
    port = int(sys.argv[2])
    with ReusableServer(("127.0.0.1", port), RangeHandler) as srv:
        srv.serve_forever()
