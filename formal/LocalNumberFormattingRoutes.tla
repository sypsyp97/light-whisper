------------------- MODULE LocalNumberFormattingRoutes -------------------
CONSTANT RawFallback
VARIABLES enabled, route, outcome, output, polished
vars == <<enabled, route, outcome, output, polished>>
Routes == {"dictation", "history", "assistant", "edit", "interim"}
Outcomes == {"skip", "error", "cancel", "same", "rewrite"}
OwnsFormat == route \in {"dictation", "history"}
Prepared == IF enabled /\ OwnsFormat THEN "formatted" ELSE "raw"
Init ==
    /\ enabled \in BOOLEAN
    /\ route \in Routes
    /\ outcome \in Outcomes
    /\ output = "pending"
    /\ polished = FALSE
Finish ==
    /\ output = "pending"
    /\ output' = CASE ~OwnsFormat -> "raw"
                  [] route = "history" /\ outcome \in {"error", "cancel"} -> "failed"
                  [] outcome = "rewrite" -> "rewritten"
                  [] RawFallback /\ outcome \in {"error", "cancel"} -> "raw"
                  [] OTHER -> Prepared
    /\ polished' = (OwnsFormat /\ outcome = "rewrite")
    /\ UNCHANGED <<enabled, route, outcome>>
Spec == Init /\ [][Finish]_vars /\ WF_vars(Finish)
PreservePrepared == output # "pending" /\ OwnsFormat /\ output # "failed" /\ outcome # "rewrite" => output = Prepared
ModeIsolation == ~OwnsFormat => output \in {"pending", "raw"}
PolishAttribution == output # "pending" => polished = (output = "rewritten")
Completion == <>(output # "pending")
=============================================================================
