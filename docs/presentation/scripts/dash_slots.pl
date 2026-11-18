use strict; use warnings;
# three segments of 8x2 slots; pattern: 1 settled, 2 recent (fades in), 0 empty
my @pat = ("1101101021011101", "1010010110120110", "1111011011112111");
my @segy = (20, 120, 220);
for my $s (0..2) {
  my @p = split //, $pat[$s];
  for my $i (0..15) {
    my ($r, $c) = (int($i / 8), $i % 8);
    my $x = 300 + $c * 42; my $y = $segy[$s] + $r * 42;
    my $v = $p[$i];
    if ($v eq '0') { print qq{<rect x="$x" y="$y" width="36" height="36" rx="6" fill="#E2ECE8"/>\n}; }
    elsif ($v eq '1') { print qq{<rect x="$x" y="$y" width="36" height="36" rx="6" fill="#0B7A6E"/>\n}; }
    else { my $d = sprintf("%.1f", 0.8 + 0.3 * $s); print qq{<rect x="$x" y="$y" width="36" height="36" rx="6" fill="#FF8A65"><animate attributeName="opacity" values="0;0;1" dur="${d}s" begin="0s"/></rect>\n}; }
  }
}
