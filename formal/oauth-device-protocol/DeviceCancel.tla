-------------------------- MODULE DeviceCancel ---------------------------
EXTENDS Naturals
CONSTANT Fault
VARIABLES owner, phase, old, signaled, saved, fresh, revoked
vars == <<owner, phase, old, signaled, saved, fresh, revoked>>

\* A prior saved account and one issued binding. At most one replacement.
Init == /\ owner = "old" /\ phase = "issued" /\ old = "none"
        /\ signaled = FALSE /\ saved = "prior" /\ fresh = FALSE /\ revoked = FALSE

Claim == /\ owner = "old" /\ phase = "issued"
         /\ phase' = "claimed" /\ old' = "held"
         /\ UNCHANGED <<owner,signaled,saved,fresh,revoked>>
Wait == /\ old = "held" /\ old' = "waiting"
        /\ UNCHANGED <<owner,phase,signaled,saved,fresh,revoked>>

\* State mutex owns cancel_challenge, begin_login, invalidate, commit and Drop.
Revoke(kind) == /\ owner = "old"
                /\ owner' = IF kind = "replace" THEN "new" ELSE "none"
                /\ phase' = IF kind = "replace" THEN "issued" ELSE "idle"
                /\ fresh' = (kind = "replace") /\ revoked' = TRUE
                /\ signaled' = (Fault # "lostWake")
                /\ saved' = IF kind = "logout" \/ (kind = "cancel" /\ Fault = "clearPrior")
                             THEN "empty" ELSE saved
                /\ UNCHANGED old
New == /\ owner = "none" /\ ~fresh
       /\ fresh' = TRUE /\ owner' = "new" /\ phase' = "issued"
       /\ UNCHANGED <<old,signaled,saved,revoked>>

\* Old cancellation after replacement cannot consume the new binding.
StaleCancel == /\ owner = "new"
               /\ owner' = IF Fault = "unboundCancel" THEN "none" ELSE owner
               /\ phase' = IF Fault = "unboundCancel" THEN "idle" ELSE phase
               /\ UNCHANGED <<old,signaled,saved,fresh,revoked>>

\* until_cancelled must observe an already closed receiver and an in-flight wake.
Release == /\ old = "waiting" /\ signaled /\ old' = "released"
           /\ UNCHANGED <<owner,phase,signaled,saved,fresh,revoked>>
DropOld == /\ old \in {"held","waiting","released"} /\ old' = "dropped"
           /\ owner' = IF owner = "old" \/ Fault = "staleDrop" THEN "none" ELSE owner
           /\ phase' = IF owner' = "none" THEN "idle" ELSE phase
           /\ UNCHANGED <<signaled,saved,fresh,revoked>>
LateCommit == /\ revoked /\ old \in {"held","waiting","released"}
              /\ saved' = IF Fault = "staleWrite" THEN "old" ELSE saved
              /\ UNCHANGED <<owner,phase,old,signaled,fresh,revoked>>

Next == Claim \/ Wait \/ Revoke("cancel") \/ Revoke("replace") \/ Revoke("logout") \/ New
        \/ StaleCancel \/ Release \/ DropOld \/ LateCommit
Spec == Init /\ [][Next]_vars /\ WF_vars(Release)
CancelKeepsSession == [][Revoke("cancel") => saved' = saved]_vars
OldCannotPersist == revoked => saved # "old"
ReplacementSurvives == [][(StaleCancel \/ DropOld) /\ owner = "new" => owner' = "new"]_vars
WakeAfterRevocation == (old = "waiting" /\ revoked) ~> (old \in {"released","dropped"})
=============================================================================
