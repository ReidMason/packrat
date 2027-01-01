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

**Tag review**:
The **Tags** suggested for an existing **Asset**, waiting for a person to accept or dismiss them.
_Avoid_: Bulk tagging, tag job

**Draft**:
A possible **Asset** started from a photo and awaiting review. It becomes an **Asset** only when a person approves it.
_Avoid_: Pending asset, upload

**Group photo**:
A photo of several things, waiting to be split into **Drafts**.
_Avoid_: Batch, collage

**Inbox**:
The **Drafts** and **Group photos** in a **Workspace** that are still being processed or need a person's attention.
_Avoid_: Queue, review list

**Access token**:
A named, revocable credential that lets an AI assistant act for a person, within both its own permissions and theirs.
_Avoid_: API key, session
