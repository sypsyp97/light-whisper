---- MODULE ExplicitNumbers ----
EXTENDS Naturals, Sequences
CONSTANT Fault
VARIABLES spans, pos, out
vars == <<spans, pos, out>>
Kinds == {"keep", "malformed", "digits", "integer", "clock", "decimal"}
Target(x) == CASE x = "integer" -> "number-out"
               [] x = "clock" -> "clock-out"
               [] x = "decimal" -> "decimal-out"
               [] OTHER -> x
Render(x) == CASE Fault = "rewrite" /\ x = "keep" -> "number-out"
               [] Fault = "split" /\ x = "malformed" -> "number-out"
               [] Fault = "miss" /\ x = "integer" -> x
               [] Fault = "time" /\ x = "decimal" -> "clock-out"
               [] Fault = "again" /\ x = "number-out" -> "changed-again"
               [] OTHER -> Target(x)
Init == /\ spans \in [1..3 -> Kinds]
        /\ pos = 1 /\ out = <<>>
Next == IF pos <= Len(spans)
        THEN /\ out' = Append(out, Render(spans[pos]))
             /\ pos' = pos + 1 /\ UNCHANGED spans
        ELSE UNCHANGED vars
Spec == Init /\ [][Next]_vars
PrefixFaithful == /\ Len(out) = pos - 1
                  /\ \A i \in 1..Len(out): out[i] = Target(spans[i])
(* Numeric characters cut off the classifier window in either spelling. For
   adjacent abstract spans, clipping must be identical after the first pass. *)
NeighborClass(x) == IF Fault # "leak" /\ x \in {"integer", "clock", "decimal",
                      "number-out", "clock-out", "decimal-out", "digits"}
                    THEN "numeric-boundary" ELSE x
NeighborStable == \A i \in 1..Len(out):
                    NeighborClass(out[i]) = NeighborClass(spans[i])
StableOutput == \A i \in 1..Len(out): Render(out[i]) = out[i]
====
