use super::{action, invalid, page_name, LayerStore, Organization, View, OWNER_GONE, PAGE_GONE};
use std::io;

impl Organization {
    /// Append and select a blank page in the current profile/folder.
    ///
    /// # Errors
    /// Returns LayerStore's capacity errors or page-number exhaustion.
    /// Errors leave both stores and their selection unchanged.
    pub fn create_page(&mut self, layers: &mut LayerStore) -> io::Result<String> {
        let active = layers.active().to_owned();
        let key = self.create_page_beside(layers, &active, None)?;
        layers.select(&key);
        Ok(key)
    }

    /// Create and select a blank page after validating its display name.
    ///
    /// # Errors
    /// Invalid names and page/layer limits leave both stores unchanged.
    pub fn create_named_page(&mut self, layers: &mut LayerStore, name: &str) -> io::Result<String> {
        let active = layers.active().to_owned();
        let key = self.create_page_beside(layers, &active, Some(name))?;
        layers.select(&key);
        Ok(key)
    }

    /// Append a blank page, named `name` if given, after the last page of the folder that holds
    /// the page `beside` (the profile's top level for a top-level page). Returns its layer key;
    /// the selection stays.
    ///
    /// # Errors
    /// An unknown `beside`, invalid names and page/layer limits leave both stores unchanged.
    pub fn create_page_beside(
        &mut self,
        layers: &mut LayerStore,
        beside: &str,
        name: Option<&str>,
    ) -> io::Result<String> {
        let name = name.map(page_name).transpose()?;
        let view = self.page_view(layers, beside, PAGE_GONE)?;
        let last = self.highest_page(layers, &view).unwrap_or(view.page);
        self.append_page(layers, view, last, name)
    }

    /// [`Self::create_page_beside`] at the top level of `profile`.
    ///
    /// # Errors
    /// Unknown profiles, invalid names and page/layer limits leave both stores unchanged.
    pub fn create_page_in_profile(
        &mut self,
        layers: &mut LayerStore,
        profile: &str,
        name: Option<&str>,
    ) -> io::Result<String> {
        let name = name.map(page_name).transpose()?;
        let mut views = layers
            .layers()
            .keys()
            .map(|key| self.view_of(key))
            .filter(|view| view.profile == profile)
            .peekable();
        if views.peek().is_none() {
            return Err(invalid("unknown profile"));
        }
        let (view, last) = match views.find(|view| view.folder.is_empty()) {
            Some(view) => {
                let last = self.highest_page(layers, &view).unwrap_or(view.page);
                (view, last)
            }
            // Only folders that lost their page are left.
            None => (View::root(profile), 0),
        };
        self.append_page(layers, view, last, name)
    }

    /// Create and enter a named child folder at page 1.
    ///
    /// # Errors
    /// Returns invalid-name, duplicate-folder, or LayerStore capacity errors.
    /// Folder names are single printable components, not paths.
    pub fn create_folder(&mut self, layers: &mut LayerStore, name: &str) -> io::Result<String> {
        let active = layers.active().to_owned();
        let key = self.create_folder_on(layers, &active, name)?;
        layers.select(&key);
        Ok(key)
    }

    /// Create the folder `name` on the page `page`, with one blank page whose layer key is
    /// returned; the selection stays.
    ///
    /// # Errors
    /// The same as [`Self::create_folder`], and an unknown `page`; both stores stay unchanged.
    pub fn create_folder_on(
        &mut self,
        layers: &mut LayerStore,
        page: &str,
        name: &str,
    ) -> io::Result<String> {
        action::validate_folder(name)?;
        let mut view = self.page_view(layers, page, OWNER_GONE)?;
        view.parent_page = Some(page.to_owned());
        view.folder.push(name.into());
        view.page = 1;
        view.page_name = None;
        if self.views.iter().any(|(key, candidate)| {
            layers.layers().contains_key(key) && candidate.same_folder(&view)
        }) {
            return Err(invalid("folder already exists"));
        }
        self.add_view(layers, view)
    }

    /// Add the page after number `last` to the folder of `view`.
    fn append_page(
        &mut self,
        layers: &mut LayerStore,
        mut view: View,
        last: u16,
        name: Option<String>,
    ) -> io::Result<String> {
        view.page = last
            .checked_add(1)
            .ok_or_else(|| invalid("page number limit reached"))?;
        view.page_name = name;
        self.add_view(layers, view)
    }

    fn add_view(&mut self, layers: &mut LayerStore, view: View) -> io::Result<String> {
        let label = view.label();
        let mut ordinal = 1u16;
        let key = loop {
            let suffix = if ordinal == 1 {
                String::new()
            } else {
                format!(" ({ordinal})")
            };
            let mut end = 64usize.saturating_sub(suffix.len()).min(label.len());
            while !label.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let candidate = format!("{}{}", label[..end].trim_end(), suffix);
            if !layers.layers().contains_key(&candidate) {
                break candidate;
            }
            ordinal = ordinal
                .checked_add(1)
                .ok_or_else(|| invalid("layer key space exhausted"))?;
        };
        // LayerStore validates all failure conditions before insertion.
        layers.create(&key)?;
        self.sync(layers);
        self.views.insert(key.clone(), view);
        Ok(key)
    }
}
