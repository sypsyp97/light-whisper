-------------------------- MODULE NumberFormat --------------------------
EXTENDS Naturals, Sequences
CONSTANT Fault
Kinds == {"text", "model", "clock", "invalid", "formatted"}
VARIABLES source, cursor, output
vars == <<source, cursor, output>>
Expected(k) == CASE k = "model" -> "rendered-model"
                 [] k = "clock" -> "rendered-clock"
                 [] OTHER -> k
Init == /\ source \in [1..3 -> Kinds]
        /\ cursor = 1
        /\ output = <<>>
Consume == /\ cursor <= Len(source)
           /\ LET k == source[cursor]
                  value == CASE Fault = "rewrite" /\ k = "invalid" -> "rendered-clock"
                             [] Fault = "miss" /\ k = "model" -> k
                             [] OTHER -> Expected(k)
              IN output' = Append(output, value)
           /\ cursor' = cursor + (IF Fault = "skip" THEN 2 ELSE 1)
           /\ UNCHANGED source
Next == Consume \/ (cursor > Len(source) /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Consume)
Contiguous == Len(output) = cursor - 1
Preserved == \A j \in 1..Len(output) :
                 source[j] \in {"text", "invalid", "formatted"} => output[j] = source[j]
Converted == \A j \in 1..Len(output) :
                 source[j] \in {"clock", "model"} => output[j] = Expected(source[j])
Finished == <>(cursor > Len(source))
=========================================================================
