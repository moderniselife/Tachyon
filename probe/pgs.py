# Writes a PGS (.sup) subtitle: a full-width box shown 2 s out of every 3.
import struct,sys
out=open(sys.argv[1],'wb'); dur=int(sys.argv[2])
def seg(t,typ,b): out.write(b'PG'+struct.pack('>IIBH',int(t*90000),0,typ,len(b))+b)
W,H=1920,1080; w,h=1200,120; x,y=360,900
def line(c):
    n=w; r=b''
    while n>0:
        k=min(n,16383); r+=bytes([0,0xC0|(k>>8),k&255,c]); n-=k
    return r+b'\0\0'
rle=b''.join(line(1 if 10<i<110 else 2) for i in range(h))
n=0
for t in range(1,dur-3,3):
    seg(t,0x16,struct.pack('>HHBHBBBB',W,H,0x10,n,0x80,0,0,1)+struct.pack('>HBBHH',0,0,0,x,y)); n+=1
    seg(t,0x17,struct.pack('>BBHHHH',1,0,x,y,w,h))
    seg(t,0x14,bytes([0,0, 1,235,128,128,255, 2,16,128,128,255]))
    d=struct.pack('>HH',w,h)+rle
    seg(t,0x15,struct.pack('>HBB',0,0,0xC0)+(len(d)).to_bytes(3,'big')+d)
    seg(t,0x80,b'')
    seg(t+2,0x16,struct.pack('>HHBHBBBB',W,H,0x10,n,0,0,0,0)); n+=1
    seg(t+2,0x17,struct.pack('>BBHHHH',1,0,x,y,w,h)); seg(t+2,0x80,b'')
