// Writes the replace-dict goldens with qpdf 11.9.0:
//   g++ -std=c++17 -I<qpdf>/include -I<build>/include generate.cc \
//       -L<build>/libqpdf -lqpdf -lcrypto -ljpeg -lz -o generate
//   ./generate   # writes foreign-dict.pdf and integer-dict.pdf here
#include <qpdf/QPDF.hh>
#include <qpdf/QPDFWriter.hh>

#include <cstdio>
#include <functional>

static void
write(char const* name, std::function<QPDFObjectHandle()> replacement)
{
    QPDF dst;
    dst.emptyPDF();
    auto stream = dst.newStream("payload");
    dst.getRoot().replaceKey("/Extra", stream);
    stream.replaceDict(replacement());
    QPDFWriter w(dst);
    w.setStaticID(true);
    w.setOutputMemory();
    w.write();
    auto buffer = w.getBufferSharedPointer();
    FILE* f = fopen(name, "wb");
    fwrite(buffer->getBuffer(), 1, buffer->getSize(), f);
    fclose(f);
}

int
main()
{
    QPDF src;
    src.emptyPDF();
    auto foreign = src.makeIndirectObject(QPDFObjectHandle::newDictionary());
    write("foreign-dict.pdf", [&] { return foreign; });
    write("integer-dict.pdf", [] { return QPDFObjectHandle::newInteger(7); });
    return 0;
}
