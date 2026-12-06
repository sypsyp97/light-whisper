----------------------------- MODULE HubDownload -----------------------------
EXTENDS Naturals
CONSTANTS BadPublish, LostCleanup, MayStall
VARIABLES phase, remaining, staging, final, checked
vars == <<phase, remaining, staging, final, checked>>
Init == /\ phase = "idle" /\ remaining = 2 /\ staging = FALSE /\ checked = FALSE
        /\ final \in {"absent", "old"}
Start == /\ phase = "idle" /\ remaining > 0
         /\ phase' = "stream" /\ staging' = TRUE /\ checked' = FALSE
         /\ remaining' = remaining - 1 /\ UNCHANGED final
Verify == /\ phase = "stream" /\ phase' = "ready" /\ checked' = TRUE
          /\ UNCHANGED <<remaining, staging, final>>
Abort == /\ phase \in {"stream", "ready"} /\ phase' = "failed"
         /\ staging' = LostCleanup /\ UNCHANGED <<remaining, checked, final>>
Publish == /\ phase = "ready" \/ (BadPublish /\ phase = "stream")
           /\ phase' = "done" /\ final' = "new" /\ staging' = FALSE
           /\ UNCHANGED <<remaining, checked>>
Retry == /\ phase = "failed" /\ remaining > 0 /\ phase' = "idle"
         /\ UNCHANGED <<remaining, checked, staging, final>>
Terminal == phase = "done" \/ (phase = "failed" /\ remaining = 0)
Stall == /\ MayStall /\ phase = "stream" /\ phase' = "stalled"
         /\ UNCHANGED <<remaining, checked, staging, final>>
Step == Start \/ Verify \/ Abort \/ Publish \/ Retry \/ Stall
Next == Step \/ ((Terminal \/ phase = "stalled") /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Step)
VerifiedPublish == final # "new" \/ checked
NoOrphan == phase \notin {"failed", "done"} \/ ~staging
Progress == <>Terminal
NoRetriedSuccess == ~(phase = "done" /\ remaining = 0)
=============================================================================
