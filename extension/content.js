// Autofill only the draft assigned to this YourLearning tab. Never submit it.
(async function () {
  try {
    const { draft } = await send("get_learning_draft");
    if (!draft) return;

    const fields = await waitFor(() => formFields(draft), 15000);
    if (!fields) throw new Error("The form isn't ready.");
    for (const [field, value] of fields) setVal(field, value);

    const activitySelected = draft.isVideo && await selectVideo();
    await sleep(0); // Let the form process its input events before checking the result.
    const filled = formFields(draft);
    if (!filled?.every(([field, value]) => field.value === value)) {
      throw new Error("Some fields didn't keep their values.");
    }

    await send("learning_draft_filled");
    showStatus(activitySelected
      ? "OWLS prefilled this draft. Review and submit the form when ready."
      : "OWLS prefilled this draft. Choose an activity type, then review and submit the form.");
  } catch (error) {
    showStatus(`OWLS couldn't finish autofill. ${error.message} Reload this tab to retry, or fill in the form manually.`);
  }

  async function send(type) {
    const response = await chrome.runtime.sendMessage({ type });
    if (!response?.ok) throw new Error(response?.message || "The extension didn't respond.");
    return response;
  }

  function formFields(draft) {
    const description = document.querySelector("textarea");
    const form = description?.closest("form") ?? document;
    const [title, url] = form.querySelectorAll('input[type="text"]:not([placeholder="yyyy/mm/dd"]), input[type="url"]');
    const dates = [...form.querySelectorAll('input[placeholder="yyyy/mm/dd"]:not(:disabled):not([readonly])')].slice(0, 2);
    const [hours, minutes] = form.querySelectorAll('input[type="number"]');
    const fields = [
      [title, draft.title],
      [url, draft.url],
      [description, draft.description],
      ...dates.map((field) => [field, draft.today]),
      [hours, String(draft.hours)],
      [minutes, String(draft.minutes)],
    ];
    return dates.length >= 1 && fields.every(([field]) => field && !field.disabled && !field.readOnly) ? fields : null;
  }

  async function selectVideo() {
    const trigger = document.querySelector('[aria-haspopup="listbox"], [role="combobox"]')
      || [...document.querySelectorAll("button")].find((button) => /activity/i.test(button.textContent));
    if (!trigger) return false;

    trigger.click();
    const video = await waitFor(() => {
      const listId = trigger.getAttribute("aria-controls") || trigger.getAttribute("aria-owns");
      const list = (listId && document.getElementById(listId)) || document.querySelector('[role="listbox"]');
      const options = list ? list.querySelectorAll('[role="option"], [role="menuitem"], li')
        : document.querySelectorAll('[role="option"], [role="menuitem"]');
      return [...options].find((option) => option.textContent.trim().toLowerCase() === "video");
    }, 2000);
    video?.click();
    return Boolean(video);
  }

  function setVal(field, value) {
    const type = field.tagName === "TEXTAREA" ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(type.prototype, "value").set.call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
    field.dispatchEvent(new Event("change", { bubbles: true }));
    if (field.placeholder === "yyyy/mm/dd") field.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
  }

  function showStatus(message) {
    const status = document.createElement("p");
    status.setAttribute("role", "status");
    status.textContent = message;
    document.body.prepend(status);
  }

  function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  async function waitFor(find, timeout) {
    const deadline = Date.now() + timeout;
    do {
      const result = find();
      if (result) return result;
      await sleep(200);
    } while (Date.now() < deadline);
    return null;
  }
})();
