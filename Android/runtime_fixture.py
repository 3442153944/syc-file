"""Loopback-only peer for BackendRestartTest. No production credentials or filesystem access."""
import base64, hashlib, json, struct, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

log_lock = threading.Lock()

def log(*args):
    with log_lock:
        print(time.strftime('%H:%M:%S'), *args, flush=True)

class Peer(BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass

    def do_GET(self):
        path=urlsplit(self.path).path
        if path.startswith('/probe/'):
            idx=int(path.split('/')[-1])
            msg=json.dumps(dict(type="file_sync",content=dict(event="task_created",task_id=idx,folder_id=7,task_type="mkdir",relative_path="remote-"+str(idx)))).encode()
            if not self.server.peer:
                self.send_error(409)
                return
            self.server.peer.sendall(b'\x81\x7e'+struct.pack('!H',len(msg))+msg)
            log('PUSH',idx)
            self.send_response(200)
            self.end_headers()
            return
        if path=='/shutdown':
            self.send_response(200)
            self.end_headers()
            threading.Thread(target=self.server.shutdown).start()
            return
        if path.endswith('/health') or path=='/health':
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"code":200,"data":{"backend_id":"fixture","status":"ok"}}')
            return
        if self.headers.get("Token")!="loopback-only":
            self.send_error(401)
            return
        if path=='/v1/ws/connect':
            key=self.headers["Sec-WebSocket-Key"]+"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            self.send_response(101)
            self.send_header('Upgrade','websocket')
            self.send_header('Connection','Upgrade')
            self.send_header('Sec-WebSocket-Accept',base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
            self.end_headers()
            self.server.peer=self.connection
            log("WS connected")
            try:
                while header:=self.rfile.read(2):
                    op,n=header[0]&15,header[1]&127
                    if op==8 or n>125:break
                    mask=self.rfile.read(4)
                    data=bytes(b^mask[i%4] for i,b in enumerate(self.rfile.read(n)))
                    if op==9:self.connection.sendall(bytes([138,n])+data)
            finally:
                if self.server.peer is self.connection:self.server.peer=None
                log("WS closed")
            return
        body=self.rfile.read(int(self.headers.get('Content-Length',0)))
        log(path,len(body))
        data={}
        if path=='/v1/sync/folder':
            data=dict(id=7,user_id=1,enabled=True,remote_path="cloud",direction="bidirectional")
        elif path in ['/v1/sync/tasks/pending','/v1/sync/conflicts']:data=[]
        elif path.endswith('/upload/init'):
            self.server.meta=json.loads(body)
            n=self.server.meta['total_size']
            data=dict(upload_id='fixture',streaming=True,total_size=n,missing=[[0,n]])
        elif path.endswith('/upload/chunk'):
            self.server.digest=hashlib.sha256(body).hexdigest()
            data=dict(length=len(body),received_bytes=len(body),complete=True)
        elif path.endswith('/upload/complete'):
            m=self.server.meta
            log("COMMIT",m["name"],self.server.digest)
            data=dict(file_name=m["name"],file_size=m["total_size"],file_hash=m["file_hash"],storage_path="cloud",synced=True)
        reply=json.dumps(dict(code=200,message="ok",data=data)).encode()
        self.send_response(200)
        self.send_header("Content-Length",str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)
    do_POST=do_GET

if __name__=='__main__':
    with ThreadingHTTPServer(("127.0.0.1",18973),Peer) as srv:
        srv.peer=None
        log("ready")
        srv.serve_forever()
