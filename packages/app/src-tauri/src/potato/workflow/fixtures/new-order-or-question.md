---
name: New order or question
version: 3
starts: watch Shopee Seller; watch LINE shop chat
sites: seller.shopee.tw
limits: 20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run
---

## What is it
kind: decide
who: Mochi, small model
→ Order: Open the order
→ Question: Draft a reply
→ Ad: Done
→ none of these: Ask to take over

## Open the order
kind: computer
who: Mochi
→ done: Update the card
→ could not: Ask to take over

## Draft a reply
kind: job
who: Mochi, small model
→ done: Send reply

Short and polite, in Traditional Chinese. Never promise a date that is not in the order.

## Send reply
kind: send
→ sent: Wait for the buyer
→ not now: Update the card

## Wait for the buyer
kind: wait
until: the buyer answers, at most 24 hours
→ happened: Is the buyer happy
→ timed out: Update the card

## Is the buyer happy
kind: decide
who: Mochi, small model
→ Yes: Update the card
→ Still asking: Draft a reply (at most 3, then → Ask to take over)
→ none of these: Ask to take over

## Ask to take over
kind: ask
→ I will answer: Update the card

## Update the card
kind: job
who: Mochi, small model
→ done: Done

## Done
kind: done
