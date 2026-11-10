# TableX Testing Guide

This guide provides step-by-step test cases for manually verifying TablePlus-parity features, bug fixes, and data workflows in TableX.

---

## 1. Staged Row Creation & Inline Cell Editing (Both Empty & Populated Tables)

### Bug Context
Previously:
1. When opening a newly created or empty table (0 rows), SQLx query execution did not return column headers because no rows were returned to inspect.
2. Clicking **+ Row** staged a row with 0 columns, rendering only a thin 3px green bar on the far left without any column headers or editable cells.
3. On populated tables, the new row was off-screen without auto-scroll, and cell editing was not focused.

### Test Steps
1. Create or open an empty table (e.g. newly created `public.new_table` with 0 rows).
2. **Verify**:
   - The column headers (e.g. `id`, `name`) are clearly visible at the top of the grid.
   - The body area shows `"No rows"` cleanly instead of empty blank space.
3. Click the **+ Row** button in the bottom toolbar (or press `Cmd+I` / `Ctrl+I`).
4. **Verify**:
   - The newly staged row immediately appears across all columns with editable cells.
   - The row number indicator on the left turns green (staged insert).
   - Column 0 immediately mounts an active text edit cursor with text input focused and ready to type.
5. Type a value in the cell (e.g., `1`), then press `Tab` or `Enter` to navigate to the next column (`name`) and type a value.
6. Notice the bottom toolbar displays pending changes count (e.g., `1 change`).
7. Press `Cmd+S` / `Ctrl+S` (or click **Commit**).
8. **Verify**: The row commits to the database, the green insert marker clears, and the new row remains in the grid.

---

## 2. Table Structure: "Add Column" Dialog & Left Nav Auto-Refresh

### Bug Context
Previously, opening `Structure` > `Add Column` showed an empty Name field and printed `invalid identifier` in the SQL preview box, disabling the `Run` button. Additionally, running DDL did not refresh the left navigation tree.

### Test Steps
1. Double click any table in the left sidebar to open it.
2. Switch to the **Structure** tab (in the top sub-bar).
3. Click the **+** button in the structure toolbar (or click **Add column**).
4. **Verify**:
   - The **Name** field defaults to `new_col` (instead of empty string).
   - The **SQL** preview shows valid DDL:
     ```sql
     ALTER TABLE "table_name" ADD COLUMN "new_col" TEXT
     ```
   - The **Run** button is **enabled** and clickable.
5. Backspace the Name field completely to make it empty.
   - **Verify**: The SQL preview updates cleanly to `"Enter a column name."` and the **Run** button is safely disabled.
6. Type a new column name, e.g., `is_active`, change the Type to `BOOLEAN` or `INTEGER`, and click **Run**.
7. **Verify**:
   - The DDL executes successfully.
   - The left sidebar relation/columns list auto-refreshes immediately to reflect the new column without requiring a disconnect/reconnect.

---

## 3. Table Designer: New Table Creation & Left Sidebar Sync

### Test Steps
1. Look at the left sidebar under the **TABLES** section.
2. Click the **+** button next to **TABLES** header.
3. The **Create Table** dialog opens:
   - Enter Table Name: `test_products`
   - Review or modify the default columns (`id INTEGER PRIMARY KEY`, `name TEXT`).
   - Click **+ Add Column** to add another column (e.g., `price REAL`).
4. Click **Create Table**.
5. **Verify**:
   - The modal executes the `CREATE TABLE` statement.
   - The left sidebar **TABLES** list immediately refreshes and displays `test_products`.
   - Double-clicking `test_products` in the sidebar opens its table tab ready for querying and data entry.

---

## 4. Multi-Cell Selection, Copy & Paste

### Test Steps
1. Open any table with data.
2. Click on cell `(row 1, col 1)`.
3. Press `Cmd+C` / `Ctrl+C`.
   - **Verify**: Single cell value is copied to the clipboard.
4. Drag to select a rectangle of multiple cells (or Shift+Click another cell).
5. Press `Cmd+C` / `Ctrl+C`.
   - **Verify**: Selected range is copied as tab-separated values (TSV), compatible with spreadsheets.
6. Click on a destination cell (e.g., in a newly staged row or another row).
7. Press `Cmd+V` / `Ctrl+V`.
   - **Verify**: Values are pasted starting exactly at the focused cell coordinates `(row, col)`.
   - Modified cells are marked with yellow pending indicators.

---

## 5. Advanced Filter Operators & Smart Literals

### Test Steps

#### Filter Operators:
1. Open the filter bar at the top of the table.
2. In the operator dropdown, verify that the following TablePlus-style operators are present and functional:
   - `=`, `!=`, `<`, `>`, `<=`, `>=`
   - `Starts with` (generates `LIKE 'prefix%'`)
   - `Ends with` (generates `LIKE '%suffix'`)
   - `IN` (accepts comma-separated values, e.g., `1, 2, 3` or `active, pending`)
   - `NOT IN`
3. Enter a value (e.g. `Starts with` `Admin`) and press `Enter`.
   - **Verify**: Grid queries only matching rows.

#### Smart Literals:
1. Double-click any cell to edit it.
2. Test the following smart literals:
   - Type `NULL` (case-insensitive) -> commits as true database `NULL`, not literal string `"NULL"`.
   - Type `DEFAULT` -> generates SQL keyword `DEFAULT`.
   - Type `NOW()` or `CURRENT_TIMESTAMP` -> evaluated according to dialect timestamp function.
   - Type `EXPR: price * 1.1` or `RAW: 1 + 1` -> passes expression directly into SQL update.
3. Press `Enter` and commit with `Cmd+S` / `Ctrl+S`.
   - **Verify**: Database receives unquoted expressions/keywords properly.

---

## 6. Foreign Key Navigation ("Go to Referenced Row")

### Test Steps
1. Open a table with foreign key columns (e.g. `orders.user_id` pointing to `users.id`).
2. Right-click the foreign key cell or click the small dropdown chevron on the cell.
3. Look for the context menu item:
   - **Go to Referenced Row ↗** (`Follow foreign key`)
4. Click **Go to Referenced Row ↗**.
5. **Verify**:
   - The referenced table (`users`) opens in a new or focused tab.
   - The view automatically filters by `id = <value>`, displaying the exact parent record.

---

## 7. Transactional Commits & Rollbacks

### Test Steps
1. Make multiple edits across different rows (e.g. edit row 1 and row 2).
2. Stage a deletion on row 3 (`Backspace` / `Delete`).
3. Press `Cmd+S` / `Ctrl+S` to commit.
4. **Verify**:
   - The query log shows the edits executed inside an atomic transaction:
     ```sql
     BEGIN;
     UPDATE ...;
     UPDATE ...;
     DELETE ...;
     COMMIT;
     ```
   - If any statement in the batch fails (e.g., constraint violation), a `ROLLBACK` is issued and pending edits remain visible in the UI for correction.
