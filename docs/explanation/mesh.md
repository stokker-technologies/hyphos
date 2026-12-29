# The Mesh

Hyphos connects one gateway to up to 16 nodes over LoRa. All share one channel, and only one can speak at a time. Most of what you notice about
the mesh follows from that.

## A Star, Not a Relay

Every node talks to the gateway directly. Nodes do not pass messages on for each other, so each must be within the gateway's range.

The gateway forwards calls without reading them. It knows whom a call is for and how urgent it is, not what it says.

## How Nodes Are Found

The gateway broadcasts a question every two seconds after it starts, and settles to once a minute. Nodes answer after a random pause of up to
half a second, so their answers rarely collide. A node that is switched on later therefore appears within about a minute, or later still
while a host keeps the gateway busy.

`hyphos nodes` shows the list the gateway keeps. A node leaves it after several missed exchanges and four minutes of silence. A node on the list has
answered before; only a call shows that it answers now.

## Lost Packets

Radio loses packets. The gateway asks up to three times, and each time the request carries the same number. A node that already did the work
recognizes the number and repeats its answer, so a retry never moves a motor twice.

If all three attempts fail, the call ends as *unavailable*. If your program itself gives up waiting, it cannot know whether the work started. A new
call is new work, so read the node's state first.

## Limited Airtime

The European band allows a device to transmit for 10% of each hour. A node counts its own time on air: it may send a short burst, then
continues at a steady rate, and waits when the next packet would exceed the limit. This holds for the gateway and for each node.

Occasional calls never notice. A loop that calls as fast as it can slows down to the steady rate. Reading the gateway itself over USB costs no
airtime.

## What Goes First

When several calls wait, the gateway sends the most important first: a stop before a normal call, and your calls before its own housekeeping. A
waiting call gains importance with time, so none waits forever.

## Trust

A node believes the sender ID in a radio packet. There is no encryption and no authentication, so anyone in range with the right radio could
call your nodes. Do not rely on the mesh to keep people out.

[Wire Protocol](../reference/wire.md) has the exact numbers.
