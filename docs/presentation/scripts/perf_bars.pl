use strict; use warnings; use utf8; binmode STDOUT, ':utf8';
# relaxed, micro 2026-12-04T21-14Z: SQLite, PostgreSQL, MySQL, wavedb/single, wavedb/multi
my @ph = (
 ["insert/s",    [4336, 11562, 6569, 23158, 93480]],
 ["read_hot/s",  [109747, 21867, 14219, 561663, 1955239]],
 ["read_disk/s", [19614, 11081, 10550, 110754, 293003]],
 ["update/s",    [6516, 15046, 5228, 8478, 16524]],
);
my @name = ("SQLite", "PostgreSQL", "MySQL", "wavedb/single", "wavedb/multi");
my @fill = ("#5D7C96", "#5D7C96", "#5D7C96", "#5EE0D0", "#FF8A65");
my @txt  = ("#B9D3DA", "#B9D3DA", "#B9D3DA", "#5EE0D0", "#FF8A65");
sub fmt { my $n = reverse shift; $n =~ s/(\d{3})(?=\d)/$1./g; return scalar reverse $n }
sub x { my $v = sprintf("%.1f", shift); $v =~ s/\./,/; $v =~ s/,0$//; return "$v×" }
my @out;
for my $i (0..$#ph) {
  my ($title, $v) = @{$ph[$i]};
  my $max = $v->[4]; my $best = (sort { $b <=> $a } @$v[0..2])[0];
  my (@r, @l);
  for my $k (0..4) {
    my $w = int($v->[$k] / $max * 340 + 0.5); $w = 3 if $w < 3;
    my $y = 6 + 52 * $k; my $dur = sprintf("%.2f", 0.8 + 0.12 * $k + 0.1 * $i);
    push @r, qq{<rect x="200" y="$y" width="$w" height="36" rx="5" fill="$fill[$k]"><animate attributeName="width" values="0;0;$w" dur="${dur}s" begin="0s"/></rect>};
    push @l, qq{<p class="vl" style="left:0; top:${\($y+2)}px; width:190px; color:$txt[$k]">$name[$k]</p>};
    my $t = fmt($v->[$k]) . ($k >= 3 ? " · " . x($v->[$k] / $best) : "");
    push @l, qq{<p class="vl" style="left:${\(200+$w+12)}px; top:${\($y+2)}px; width:260px; color:$txt[$k]">$t</p>};
  }
  push @out, qq{<div class="stack" style="gap:8px">\n<p class="bytes-l">$title</p>\n<div class="host" style="width:816px; height:262px">\n<svg style="position:absolute; left:0; top:0" width="816" height="262" viewBox="0 0 816 262" aria-label="$title: } . join(", ", map { "$name[$_] " . fmt($v->[$_]) } 0..4) . qq{">\n} . join("\n", @r) . "\n</svg>\n" . join("\n", @l) . "\n</div>\n</div>";
}
print join("\n", @out), "\n";
