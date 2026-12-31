# qpdf 12.4.3 linearization layout fixtures

Hand-built inputs (`generate.py`) and the output qpdf 12.4.3 writes for
`qpdf --static-id --linearize --object-streams=<mode> input.pdf output.pdf`,
run in a directory holding the input as `input.pdf`:

| input | mode | covers |
| --- | --- | --- |
| `linearize-direct-outlines.pdf` | disable | a direct `/Outlines` dictionary: the outline hint table starts at the first outline item |
| `linearize-trailer-without-size.pdf` | generate | a trailer without `/Size`: the first-page cross-reference stream has no `/Size` either |
| `linearize-useoutlines-objstm.pdf` | preserve | outlines inside a preserved object stream under `/PageMode /UseOutlines` |
| `linearize-many-outlines-objstm.pdf` | generate | 150 outline items at generation 1 under `/PageMode /UseOutlines`, split over two generated object streams; the one holding only outline items joins the first page |

Each case has `<name>.out.pdf` (the output), `<name>.stderr` and `<name>.exit`.
