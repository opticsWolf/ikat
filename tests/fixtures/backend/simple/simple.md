# A Note on Measuring Sorting-Algorithm Run Times

## Abstract

Run-time measurements of sorting algorithms are only comparable when the
input model, the machine state and the timing method are stated together. We
describe a small measurement protocol — fixed input generators, warm-up runs,
repeated trials, and the *median* rather than the mean — and apply it to three
algorithms across five input sizes. The protocol is deliberately cheap: it
needs no instrumented build and no special hardware, and it reproduces to
within a few percent on a quiet machine.

## Introduction

Sorting is the standard example in every algorithms course, and the standard
mistake is to compare implementations rather than algorithms. A comparison
sort moves elements, a distribution sort counts keys, and a hybrid switches
between the two; measuring all three with one harness — and one input
generator — is fairer than measuring each with its own [Quicksort: `hoare1962`].
The protocol below is the one we recommend, and the run times in Section 3
follow it exactly.

## Protocol

Every measurement follows the same five steps, in this order.

1. Generate the input from a seeded key stream, so the same seed gives the same array on any machine.
2. Copy the generated array before each trial: an in-place sort destroys its input.
3. Run three warm-up passes and discard them — the first touch of the pages dominates otherwise.
4. Run R = 15 timed trials and keep the median wall time[^median].
5. Report the median with the interquartile range, the seed, and the machine.

The total cost of a trial is not the sort alone:

$$T(n) = \sum_{i=1}^{R} \frac{t_i}{R} + \epsilon(n)$$

Allocation, comparison and page faults all contribute, and for small arrays the
comparison count is the smallest part of it. We therefore report against `n`
rather than against the comparison count, and we grow `n` by a factor of four
so that a trend line is visible above the noise.

### Input models

Four input models cover most of the behaviour worth seeing: *uniform* (keys
drawn at random), *sorted* (already ascending), *reversed*, and
*nearly-sorted* (a small number of adjacent swaps in an otherwise sorted
array). The last two separate the algorithms that degrade — insertion sort
with a reversed input, for one — from the ones that do not, which is a good
reason to keep both in the table rather than in a footnote.

## Results

The median of fifteen trials on one machine is reported below. The expected
comparison count of a randomised quicksort at rank x is the integral

$$C(n) = \int_{0}^{1} n \log_2 \frac{1}{x} dx = \frac{n}{\ln 2}$$

and the measured slope agrees with the predicted one to within the run-to-run
spread, which is the only claim the data supports
[Taillard: `taillard2019`].

## Appendix

| Algorithm | Model     | n = 1e3 | n = 1e4 | n = 1e5 | n = 1e6 |
|:----------|:----------|--------:|--------:|--------:|--------:|
| insertion | uniform   |    0.41 |    4.20 |   48.10 |  540.00 |
| insertion | sorted     |    0.02 |    0.21 |    2.40 |   27.00 |
| insertion | reversed   |    0.83 |    8.40 |   96.20 | 1080.00 |
| quicksort | uniform   |    0.12 |    1.30 |   15.40 |  182.00 |
| quicksort | sorted     |    0.11 |    1.25 |   14.90 |  176.00 |
| merge     | uniform   |    0.19 |    2.10 |   24.80 |  281.00 |

Rows are grouped by algorithm, and the sorted and reversed inputs are kept
apart because they are the two cases where insertion sort is either nearly
free or worst-case. Times are milliseconds, the median of fifteen trials on
one machine.

[^median]: We use the median rather than the mean: a single scheduling hiccup moves a mean by more than it moves any other summary, and the hiccup is invisible in the report.
