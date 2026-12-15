---- MODULE BadgeEdits ----
EXTENDS Naturals
CONSTANT IgnoreDigit
VARIABLE candidate
Choices == [brand : {"audi", "bmw"}, letter : {"Q", "X"}, digit : {5, 7},
            prefix : {"original", "changed"}]
Init == candidate \in Choices
Next == UNCHANGED candidate
Spec == Init /\ [][Next]_candidate
Accepted == candidate.brand = "audi" /\ candidate.letter = "Q"
            /\ (IgnoreDigit \/ candidate.digit = 5) /\ candidate.prefix = "original"
Exact == candidate = [brand |-> "audi", letter |-> "Q", digit |-> 5, prefix |-> "original"]
PreservesEdits == Accepted = Exact
====
