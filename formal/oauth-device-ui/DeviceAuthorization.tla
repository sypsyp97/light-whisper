------------------------ MODULE DeviceAuthorization ------------------------
EXTENDS Naturals
CONSTANT Policy
VARIABLES phase, visible, polls, attempts, cancelledId, errorNotice
vars == <<phase, visible, polls, attempts, cancelledId, errorNotice>>

Init == /\ phase = "idle" /\ visible = FALSE /\ polls = 0 /\ attempts = 0
        /\ cancelledId = 0 /\ errorNotice = FALSE
Click == /\ phase = "idle" /\ attempts < 2
         /\ phase' = "request" /\ attempts' = attempts + 1
         /\ cancelledId' = 0 /\ errorNotice' = FALSE
         /\ UNCHANGED <<visible, polls>>
Challenge == /\ phase = "request" /\ phase' = "waiting" /\ visible' = TRUE
             /\ polls' = IF Policy = "manual" THEN 0 ELSE 1
             /\ UNCHANGED <<attempts, cancelledId, errorNotice>>
Cancel == /\ phase = "waiting" /\ phase' = "cancelling"
          /\ cancelledId' = IF Policy = "wrongId" THEN 0 ELSE attempts
          /\ UNCHANGED <<attempts, visible, polls, errorNotice>>
Finish == /\ phase \in {"waiting", "request"}
          /\ phase' = "idle" /\ polls' = 0
          /\ visible' = (Policy = "retain" /\ visible)
          /\ errorNotice' \in BOOLEAN
          /\ UNCHANGED <<attempts, cancelledId>>
CancelFinish == /\ phase = "cancelling" /\ phase' = "idle"
                /\ polls' = 0 /\ visible' = FALSE
                /\ errorNotice' = (Policy = "notifyCancel")
                /\ UNCHANGED <<attempts, cancelledId>>
Next == Click \/ Challenge \/ Finish \/ Cancel \/ CancelFinish
Spec == Init /\ [][Next]_vars
Pending == (phase \in {"waiting", "cancelling"}) => (visible /\ polls = 1)
Cleared == (phase = "idle") => (~visible /\ polls = 0)
CancelIdentity == (phase = "cancelling") => (cancelledId = attempts)
SilentCancel == (phase = "idle" /\ cancelledId # 0) => ~errorNotice
=============================================================================
