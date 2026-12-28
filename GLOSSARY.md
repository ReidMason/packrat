# Packrat

Packrat tracks what people own and where it lives.

## Language

**Workspace**:
A separate inventory with its own **Assets**, **Tags** and members.
_Avoid_: Tenant, account

**Asset**:
A thing worth tracking, such as a spanner, a toolbox or a garage.
_Avoid_: Item, entity

**Container**:
An **Asset** marked as able to hold other **Assets**. It can itself be held by another **Container**.
_Avoid_: Storage place, bin

**Location**:
The **Container** that directly holds an **Asset**.
_Avoid_: Parent, place

**Tag**:
A **Workspace**-wide label that groups **Assets** by what they are, regardless of **Location**.
_Avoid_: Category, label

**Suggestion**:
Proposed details for an **Asset**, such as its name, **Tags** or **Location**, which a person can accept or override.
_Avoid_: Prediction, recommendation

**Draft**:
A possible **Asset** started from a photo and awaiting review. It becomes an **Asset** only when a person approves it.
_Avoid_: Pending asset, upload

**Inbox**:
The **Drafts** in a **Workspace** that have not yet been approved or discarded.
_Avoid_: Queue, review list
