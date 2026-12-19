"""Stands in for `shoal rpc`: relays standard input and output to the
session served on the socket that the first argument names."""
import os
import socket
import sys
import threading

connection = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
connection.connect(sys.argv[1])


def forward_input():
    while True:
        data = os.read(0, 65536)
        if not data:
            connection.shutdown(socket.SHUT_WR)
            return
        connection.sendall(data)


threading.Thread(target=forward_input, daemon=True).start()
while True:
    data = connection.recv(65536)
    if not data:
        break
    os.write(1, data)
