#!/usr/bin/env python3
"""Write the hand-built inputs into the directory given as argv[1]."""
import struct,sys
def build(objs, groups, out):
    # objs: {num: bytes}; groups: {stream_num: [member nums]}
    member={m:s for s,ms in groups.items() for m in ms}
    body=b"%PDF-1.5\n"; offs={}
    allnums=sorted(set(objs)|set(groups))
    for s,ms in groups.items():
        hdr=b""; data=b""
        for m in ms:
            hdr+=b"%d %d "%(m,len(data)); data+=objs[m]+b"\n"
        content=hdr+data
        objs[s]=b"<< /Type /ObjStm /N %d /First %d /Length %d >>\nstream\n"%(len(ms),len(hdr),len(content))+content+b"\nendstream"
    for n in allnums:
        if n in member: continue
        offs[n]=len(body); body+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
    xn=max(allnums)+1; size=xn+1
    rows=b"\x00"+struct.pack(">IH",0,65535)
    for n in range(1,size):
        if n==xn: rows+=b"\x01"+struct.pack(">IH",len(body),0)
        elif n in member: rows+=b"\x02"+struct.pack(">IH",member[n],groups[member[n]].index(n))
        else: rows+=b"\x01"+struct.pack(">IH",offs[n],0)
    xoff=len(body)
    body+=b"%d 0 obj\n<< /Type /XRef /Size %d /W [1 4 2] /Root 1 0 R /Length %d >>\nstream\n"%(xn,size,len(rows))+rows+b"\nendstream\nendobj\nstartxref\n%d\n%%%%EOF\n"%xoff
    with open(out, "wb") as f:
        f.write(body)
import sys
d=sys.argv[1]
P=lambda: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>"
# A: direct /Outlines with indirect items, classic xref
def classic(objs, trailer, out):
    body=b"%PDF-1.4\n"; offs={}
    for n in sorted(objs):
        offs[n]=len(body); body+=b"%d 0 obj\n"%n+objs[n]+b"\nendobj\n"
    x=len(body); size=max(objs)+1
    body+=b"xref\n0 %d\n0000000000 65535 f \n"%size
    for n in range(1,size): body+=b"%010d 00000 n \n"%offs[n]
    body+=b"trailer\n"+trailer+b"\nstartxref\n%d\n%%%%EOF\n"%x
    with open(out, "wb") as f:
        f.write(body)
classic({1:b"<< /Type /Catalog /Pages 2 0 R /Outlines << /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >> >>",
 2:b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",3:P(),4:P(),
 5:b"<< /Title (One) /Dest [4 0 R /Fit] >>"}, b"<< /Root 1 0 R /Size 6 >>", d+"/linearize-direct-outlines.pdf")
classic({1:b"<< /Type /Catalog /Pages 2 0 R >>",2:b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",3:P(),4:P()},
 b"<< /Root 1 0 R >>", d+"/linearize-trailer-without-size.pdf")
# C: outlines inside an object stream, /PageMode /UseOutlines
build({1:b"<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R /PageMode /UseOutlines >>",
 2:b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",3:P(),4:P(),
 5:b"<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>",6:b"<< /Title (One) /Parent 5 0 R /Dest [4 0 R /Fit] >>"},
 {7:[5,6]}, d+"/linearize-useoutlines-objstm.pdf")
# D: 150 outline items at generation 1 under /PageMode /UseOutlines; generated
# object streams split them over two streams, one holding only outline items
def classic_gen(objs, trailer, out):
    body=b"%PDF-1.5\n"; offs={}
    for n in sorted(objs):
        g,o=objs[n]; offs[n]=len(body); body+=b"%d %d obj\n"%(n,g)+o+b"\nendobj\n"
    x=len(body); size=max(objs)+1
    body+=b"xref\n0 %d\n0000000000 65535 f \n"%size
    for n in range(1,size): body+=b"%010d %05d n \n"%(offs[n],objs[n][0])
    body+=b"trailer\n"+trailer+b"\nstartxref\n%d\n%%%%EOF\n"%x
    with open(out, "wb") as f:
        f.write(body)
items=150
many={1:(0,b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 1 R /PageMode /UseOutlines >>"),
 2:(0,b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
 3:(0,b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>"),
 4:(1,b"<< /Type /Outlines /First 5 1 R /Last %d 1 R /Count %d >>"%(4+items,items))}
for i in range(items):
    n=5+i
    item=b"<< /Title (I%d) /Parent 4 1 R /Dest [3 0 R /Fit]"%i
    if i>0: item+=b" /Prev %d 1 R"%(n-1)
    if i<items-1: item+=b" /Next %d 1 R"%(n+1)
    many[n]=(1,item+b" >>")
classic_gen(many, b"<< /Root 1 0 R /Size %d >>"%(5+items), d+"/linearize-many-outlines-objstm.pdf")
