----------------------- MODULE CatalogAfterLogin -----------------------
CONSTANT Policy
VARIABLES selected, pending, catalog, refreshed
vars == <<selected, pending, catalog, refreshed>>
Providers == {"grok", "chatgpt", "other"}
Init == /\ selected \in Providers /\ pending = "none"
        /\ catalog = selected /\ refreshed = FALSE
Start == /\ pending = "none" /\ selected # "other"
         /\ pending' = selected /\ refreshed' = FALSE
         /\ UNCHANGED <<selected, catalog>>
Switch == /\ selected' \in Providers \ {selected}
          /\ catalog' = selected' /\ refreshed' = FALSE /\ UNCHANGED pending
Finish == /\ pending # "none" /\ pending' = "none"
          /\ refreshed' = (selected = pending /\ Policy # "skip")
          /\ catalog' = IF Policy = "captured" THEN pending ELSE selected
          /\ UNCHANGED selected
Next == Start \/ Switch \/ Finish
Spec == Init /\ [][Next]_vars
CurrentCatalog == catalog = selected
RefreshCurrent == [][(Finish /\ selected = pending) => refreshed']_vars
=========================================================================
