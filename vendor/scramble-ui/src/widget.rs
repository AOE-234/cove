//! Delegation macro for single-child `iced::advanced::Widget` wrappers.

/// Generates forwarding `iced::advanced::Widget` methods for a single-child
/// wrapper widget whose child `Element` lives in `self.<field>` (named or tuple
/// index, e.g. `self.content` or `self.0`) at `tree.children[0]`.
///
/// Invoke inside an `impl Widget<...> for MyWidget { ... }` block, listing the
/// exact trait methods to forward while writing any customized methods normally:
///
/// ```ignore
/// impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Wrapper<'a, M> {
///     delegate_widget!(self.content, M =>
///         children, diff, size, size_hint, layout, operate, mouse_interaction, overlay
///     );
///
///     fn draw(...) { /* custom drawing */ }
/// }
/// ```
///
/// For generic `Theme`/`Renderer` implementations, pass them explicitly:
///
/// ```ignore
/// delegate_widget!(self.content, M, Theme, Renderer =>
///     children, diff, size, size_hint, layout, operate, update, mouse_interaction, overlay
/// );
/// ```
#[macro_export]
macro_rules! delegate_widget {
    (fill) => {
        fn size(&self) -> ::iced::Size<::iced::Length> {
            ::iced::Size::new(::iced::Length::Fill, ::iced::Length::Fill)
        }

        fn layout(
            &mut self,
            _: &mut ::iced::advanced::widget::Tree,
            _: &::iced::Renderer,
            limits: &::iced::advanced::layout::Limits,
        ) -> ::iced::advanced::layout::Node {
            ::iced::advanced::layout::Node::new(limits.max())
        }
    };
    (self.$child:tt, $message:ty => $($method:ident),+ $(,)?) => {
        $crate::delegate_widget!(
            self.$child, $message, ::iced::Theme, ::iced::Renderer => $($method),+
        );
    };
    (self.$child:tt, $message:ty, $theme:ty, $renderer:ty => $($method:ident),+ $(,)?) => {
        $(
            $crate::delegate_widget!(@method self.$child, $message, $theme, $renderer, $method);
        )+
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, children) => {
        fn children(&self) -> ::std::vec::Vec<::iced::advanced::widget::Tree> {
            ::std::vec![::iced::advanced::widget::Tree::new(&self.$child)]
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, diff) => {
        fn diff(&self, tree: &mut ::iced::advanced::widget::Tree) {
            tree.diff_children(::std::slice::from_ref(&self.$child));
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, size) => {
        fn size(&self) -> ::iced::Size<::iced::Length> {
            self.$child.as_widget().size()
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, size_hint) => {
        fn size_hint(&self) -> ::iced::Size<::iced::Length> {
            self.$child.as_widget().size_hint()
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, layout) => {
        fn layout(
            &mut self,
            tree: &mut ::iced::advanced::widget::Tree,
            renderer: &$renderer,
            limits: &::iced::advanced::layout::Limits,
        ) -> ::iced::advanced::layout::Node {
            self.$child
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits)
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, operate) => {
        fn operate(
            &mut self,
            tree: &mut ::iced::advanced::widget::Tree,
            layout: ::iced::advanced::Layout<'_>,
            renderer: &$renderer,
            operation: &mut dyn ::iced::advanced::widget::Operation,
        ) {
            self.$child
                .as_widget_mut()
                .operate(&mut tree.children[0], layout, renderer, operation);
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, update) => {
        fn update(
            &mut self,
            tree: &mut ::iced::advanced::widget::Tree,
            event: &::iced::Event,
            layout: ::iced::advanced::Layout<'_>,
            cursor: ::iced::mouse::Cursor,
            renderer: &$renderer,
            clipboard: &mut dyn ::iced::advanced::Clipboard,
            shell: &mut ::iced::advanced::Shell<'_, $message>,
            viewport: &::iced::Rectangle,
        ) {
            self.$child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, draw) => {
        fn draw(
            &self,
            tree: &::iced::advanced::widget::Tree,
            renderer: &mut $renderer,
            theme: &$theme,
            style: &::iced::advanced::renderer::Style,
            layout: ::iced::advanced::Layout<'_>,
            cursor: ::iced::mouse::Cursor,
            viewport: &::iced::Rectangle,
        ) {
            self.$child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, mouse_interaction) => {
        fn mouse_interaction(
            &self,
            tree: &::iced::advanced::widget::Tree,
            layout: ::iced::advanced::Layout<'_>,
            cursor: ::iced::mouse::Cursor,
            viewport: &::iced::Rectangle,
            renderer: &$renderer,
        ) -> ::iced::mouse::Interaction {
            self.$child.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                cursor,
                viewport,
                renderer,
            )
        }
    };
    (@method self.$child:tt, $message:ty, $theme:ty, $renderer:ty, overlay) => {
        fn overlay<'b>(
            &'b mut self,
            tree: &'b mut ::iced::advanced::widget::Tree,
            layout: ::iced::advanced::Layout<'b>,
            renderer: &$renderer,
            viewport: &::iced::Rectangle,
            translation: ::iced::Vector,
        ) -> ::std::option::Option<
            ::iced::advanced::overlay::Element<'b, $message, $theme, $renderer>,
        > {
            self.$child.as_widget_mut().overlay(
                &mut tree.children[0],
                layout,
                renderer,
                viewport,
                translation,
            )
        }
    };
}
